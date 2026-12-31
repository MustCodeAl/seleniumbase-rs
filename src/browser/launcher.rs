//! Local WebDriver binary launcher and port discovery.
//!
//! This module starts the driver a browser needs (`chromedriver`, `geckodriver`
//! for Firefox, `msedgedriver` for Edge, and the drivers of Opera, Safari and
//! Internet Explorer) on a free port when the crate manages the driver's
//! lifecycle, downloading chromedriver, geckodriver and msedgedriver when none
//! is found.

use std::io::{BufRead as _, BufReader};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use tokio::sync::oneshot;

use crate::base::binaries::{DOWNLOADS_DIR, downloaded_driver};
use crate::base::config::{Browser, BrowserConfig};
use crate::base::driver_access::{
    CodeSignature, killed_by_the_system, make_runnable_async, spawn_repairing_async,
};
use crate::browser::binary_async::locate_async;
use crate::browser::chrome_for_testing::install_chromedriver;
use crate::browser::downloader::download_chrome_driver_for;
use crate::browser::driver_install::{install_geckodriver, install_msedgedriver};
use crate::browser::driver_version::{Fit, binary_major, binary_major_for, fit};

use crate::base::options::{DriverVersion, LaunchSwitch};
use crate::common::orphan_guard::OrphanGuard;
use crate::error::{ErrorKind, SeleniumBaseError};
use crate::undetected::patcher::find_system_chrome;

/// A running WebDriver process launched by the crate.
///
/// The driver is ended when this value is dropped, so a session that failed to
/// start does not leave it running, on every system. On Unix the driver and the
/// browser it starts also end with this program when the program is killed
/// without quitting them.
/// With no Tokio runtime current, dropping waits until the process is reaped.
/// On a runtime, the wait runs on the blocking pool, so a worker is not stalled.
pub struct DriverProcess {
    /// Loopback HTTP endpoint URL (`http://127.0.0.1:<port>`) where the driver listens.
    pub url: String,
    /// Taken when the process is reaped, so `kill` can move it onto the blocking pool.
    child: Option<Child>,
    pid: u32,
    _guard: OrphanGuard,
}

impl std::fmt::Debug for DriverProcess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriverProcess")
            .field("url", &self.url)
            .field("pid", &self.pid)
            .finish_non_exhaustive()
    }
}

impl DriverProcess {
    /// The operating system's id of the driver process.
    #[must_use]
    pub fn id(&self) -> u32 {
        self.pid
    }

    /// Ends the driver.
    ///
    /// `Child::wait` blocks. A current Tokio runtime reaps the process on its
    /// blocking pool, so a worker is not stalled. With no runtime, this thread
    /// waits.
    pub fn kill(&mut self) {
        if let Some(child) = self.child.take() {
            reap_child(child);
        }
    }
}

impl Drop for DriverProcess {
    fn drop(&mut self) {
        // Ending an exited process again only returns an error, ignored here.
        self.kill();
    }
}

pub(crate) use crate::base::virtual_display::reap_child;

#[cfg(all(test, unix))]
mod driver_process_tests {
    use super::*;

    fn running(pid: u32) -> bool {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    /// A driver whose session failed to start is dropped, never quit; it must
    /// end too (Windows has no process-group watcher to do it).
    #[test]
    fn a_dropped_driver_process_is_ended() {
        let child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn task or process");
        let pid = child.id();
        let driver = DriverProcess {
            url: "http://127.0.0.1:1".to_owned(),
            child: Some(child),
            pid,
            // A watcher with nothing enrolled, so only the drop can end `sleep`.
            _guard: OrphanGuard::start(),
        };
        assert!(running(pid));
        drop(driver);
        assert!(!running(pid), "the driver outlived its handle");
    }
}

/// Launch a local chromedriver on a free port and return its WebDriver URL.
///
/// If the system will not run the driver, it is repaired once and started
/// again: a missing execute permission is added, and on macOS the quarantine
/// flag is removed and a binary whose signature no longer matches (the system
/// kills it as it starts) is signed again. See
/// [`driver_access`](crate::browser::driver_access).
///
/// # Errors
///
/// Returns [`ErrorKind::BrowserLaunch`] or
/// [`ErrorKind::Io`] if the binary cannot be located,
/// repaired, or started.
pub async fn launch_chromedriver() -> Result<DriverProcess, SeleniumBaseError> {
    let binary = ensure_chromedriver_binary().await?;
    launch_chromedriver_at(&binary, None).await
}

/// Launch the chromedriver at `binary` on the port configured by
/// `SB_CHROMEDRIVER_PORT` (or an ephemeral free port when `0` or unset), with
/// the repairs of [`launch_chromedriver`].
///
/// `display` is the X display (such as `:99`) that the browser the driver starts
/// opens its window on; `None` leaves the environment as it is.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] if an explicit `SB_CHROMEDRIVER_PORT`
/// is already in use, or [`ErrorKind::BrowserLaunch`] / [`ErrorKind::Io`] if
/// allocating a port, repairing the binary, or spawning `chromedriver` fails.
pub async fn launch_chromedriver_at(
    binary: &Path,
    display: Option<&str>,
) -> Result<DriverProcess, SeleniumBaseError> {
    let preferred_port = crate::config::RuntimeConfig::from_env_lenient()
        .0
        .chromedriver_port;
    let binary_buf = binary.to_path_buf();
    let display_owned = display.map(str::to_owned);
    let guard = OrphanGuard::start();
    let group = guard.process_group();
    let (child, port) = tokio::task::spawn_blocking(move || {
        launch_chromedriver_with_group(
            &binary_buf,
            preferred_port,
            display_owned.as_deref(),
            Some(group),
        )
    })
    .await
    .map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::BrowserLaunch {
                binary: binary.display().to_string(),
                reason: "chromedriver launch task failed".to_owned(),
            },
            error,
        )
    })??;

    let pid = child.id();
    Ok(DriverProcess {
        url: format!("http://127.0.0.1:{port}"),
        child: Some(child),
        pid,
        _guard: guard,
    })
}

/// Launch the chromedriver at `binary` on `preferred_port` (`0` selects an
/// ephemeral free port), waiting until it accepts connections on `127.0.0.1`.
///
/// `display` sets the `DISPLAY` environment variable (such as `:99`) inherited
/// by the driver and any browser window it starts; `None` leaves `DISPLAY`
/// unchanged. Permission, Gatekeeper quarantine, and macOS code-signature
/// repairs apply automatically as in [`launch_chromedriver`].
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`] when `preferred_port` is non-zero and
/// already in use on `127.0.0.1`, or [`ErrorKind::BrowserLaunch`] /
/// [`ErrorKind::Io`] when port discovery, binary repair, or starting
/// `chromedriver` fails.
pub fn launch_chromedriver_at_port(
    binary: &Path,
    preferred_port: u16,
    display: Option<&str>,
) -> Result<(Child, u16), SeleniumBaseError> {
    launch_chromedriver_with_group(binary, preferred_port, display, None)
}

fn resolve_chromedriver_port(preferred_port: u16) -> Result<u16, SeleniumBaseError> {
    if preferred_port == 0 {
        find_free_port()
    } else {
        choose_debug_port(
            preferred_port,
            DebugPortFallback::ExactOnly,
            port_is_free,
            find_free_port,
        )
    }
}

fn launch_chromedriver_with_group(
    binary: &Path,
    preferred_port: u16,
    display: Option<&str>,
    group: Option<crate::common::orphan_guard::ProcessGroup>,
) -> Result<(Child, u16), SeleniumBaseError> {
    let port = resolve_chromedriver_port(preferred_port)?;
    let binary_str = binary.display().to_string();
    let configure = |command: &mut std::process::Command| {
        command
            .arg(format!("--port={port}"))
            .arg("--disable-dev-shm-usage")
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(display) = display {
            command.env("DISPLAY", display);
        }
        if let Some(group) = group {
            group.enroll(command);
        }
    };
    let mut child =
        crate::base::driver_access::spawn_repairing(binary, configure).inspect_err(|err| {
            err.log_in_context("launch_chromedriver");
        })?;

    let mut repaired = false;
    loop {
        let mut ready_rx = child.stdout.take().map(watch_chromedriver_stdout);
        match wait_for_chromedriver_ready_blocking(
            port,
            Duration::from_secs(15),
            &binary_str,
            &mut child,
            &mut ready_rx,
        )? {
            Waited::Ready => break,
            Waited::Exited(status)
                if cfg!(target_os = "macos") && !repaired && killed_by_the_system(status) =>
            {
                // macOS kills a driver whose signature or quarantine flag it
                // rejects. Fix the file and start it once more.
                repaired = true;
                crate::base::driver_access::make_runnable(binary, CodeSignature::Resign)?;
                child = crate::base::driver_access::spawn_repairing(binary, configure)?;
            }
            Waited::Exited(status) => {
                let err = SeleniumBaseError::browser_launch(
                    binary_str,
                    format!("chromedriver exited as it started ({status})"),
                );
                err.log_in_context("launch_chromedriver");
                return Err(err);
            }
        }
    }

    Ok((child, port))
}

fn wait_for_chromedriver_ready_blocking(
    port: u16,
    timeout: Duration,
    binary: &str,
    child: &mut Child,
    ready_rx: &mut Option<oneshot::Receiver<()>>,
) -> Result<Waited, SeleniumBaseError> {
    let addr = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port));
    let started = Instant::now();
    let deadline = started + timeout;
    loop {
        if let Some(rx) = ready_rx.as_mut() {
            match rx.try_recv() {
                Ok(()) | Err(oneshot::error::TryRecvError::Closed) => *ready_rx = None,
                Err(oneshot::error::TryRecvError::Empty) => {}
            }
        }
        if std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(50)).is_ok() {
            return Ok(Waited::Ready);
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Ok(Waited::Exited(status));
        }
        if Instant::now() >= deadline {
            reap_child_blocking(child);
            let err = SeleniumBaseError::browser_launch(
                binary.to_owned(),
                format!("the driver did not accept connections on {addr} within {timeout:?}"),
            );
            err.log_in_context("wait_for_chromedriver_ready");
            return Err(err);
        }
        let elapsed = started.elapsed();
        let step = if elapsed < Duration::from_millis(10) {
            Duration::from_micros(500)
        } else if elapsed < Duration::from_millis(50) {
            Duration::from_millis(2)
        } else {
            Duration::from_millis(5)
        };
        std::thread::sleep(step);
    }
}

fn reap_child_blocking(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// How waiting for the driver's port ended.
enum Waited {
    /// The driver accepts connections.
    Ready,
    /// The driver process ended first.
    Exited(ExitStatus),
}

/// Find an unused TCP port on localhost.
pub(crate) fn find_free_port() -> Result<u16, SeleniumBaseError> {
    let addr = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
    let listener = TcpListener::bind(addr).map_err(|e| {
        SeleniumBaseError::new(
            ErrorKind::BrowserLaunch {
                binary: "127.0.0.1:0".to_owned(),
                reason: "bind failed".to_owned(),
            },
            e,
        )
    })?;
    let port = listener.local_addr().map_err(|e| {
        SeleniumBaseError::new(
            ErrorKind::BrowserLaunch {
                binary: "127.0.0.1:0".to_owned(),
                reason: "local_addr failed".to_owned(),
            },
            e,
        )
    })?;
    drop(listener);
    Ok(port.port())
}

/// Whether nothing listens on `port` of localhost, where Chrome's remote
/// debugger binds.
pub(crate) fn port_is_free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Whether [`choose_debug_port`] may fall back to an ephemeral port when the
/// requested port is already bound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DebugPortFallback {
    /// Fail with `InvalidConfig` if the requested port is busy.
    ExactOnly,
    /// Pick any available ephemeral port if the requested port is busy.
    AllowEphemeral,
}

/// The port Chrome's remote debugger takes: `port` when `is_free` says it is
/// free; otherwise, when `fallback` is [`DebugPortFallback::AllowEphemeral`]
/// (the default port was asked for, not a named one), the port `pick` gives;
/// otherwise an error.
///
/// # Errors
///
/// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) for a named port that is busy,
/// or the error of `pick`.
pub(crate) fn choose_debug_port(
    port: u16,
    fallback: DebugPortFallback,
    is_free: impl Fn(u16) -> bool,
    pick: impl FnOnce() -> Result<u16, SeleniumBaseError>,
) -> Result<u16, SeleniumBaseError> {
    if is_free(port) {
        return Ok(port);
    }
    if fallback == DebugPortFallback::ExactOnly {
        return Err(SeleniumBaseError::invalid_config(format!(
            "port {port} is already in use"
        )));
    }
    let other = pick()?;
    tracing::info!(
        port,
        other,
        "the remote debugger's port is in use; using another"
    );
    Ok(other)
}

async fn path_exists_async(path: &Path) -> bool {
    match tokio::fs::try_exists(path).await {
        Ok(exists) => exists,
        Err(error) => {
            tracing::debug!(%error, path = %path.display(), "could not check whether path exists");
            false
        }
    }
}

/// Watches `chromedriver`'s piped `stdout` for its startup-ready banner and
/// then drains the pipe to EOF so the child never blocks on a full pipe buffer.
fn watch_chromedriver_stdout(stdout: ChildStdout) -> oneshot::Receiver<()> {
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::with_capacity(128);
        let mut sender = Some(tx);
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if line.contains("was started successfully") {
                        if let Some(tx) = sender.take()
                            && tx.send(()).is_err()
                        {
                            tracing::trace!("chromedriver readiness waiter already dropped");
                        }
                        if let Err(error) = std::io::copy(&mut reader, &mut std::io::sink()) {
                            tracing::trace!(%error, "chromedriver stdout drain ended");
                        }
                        break;
                    }
                }
            }
        }
    });
    rx
}

/// Poll the port until the driver accepts a TCP connection, its process ends,
/// or the timeout passes.
async fn wait_for_port(
    port: u16,
    timeout: Duration,
    binary: &str,
    child: &mut Child,
) -> Result<Waited, SeleniumBaseError> {
    let addr = format!("127.0.0.1:{port}");
    let started = Instant::now();
    let deadline = started + timeout;
    loop {
        if tokio::net::TcpStream::connect(&addr).await.is_ok() {
            return Ok(Waited::Ready);
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Ok(Waited::Exited(status));
        }
        if Instant::now() >= deadline {
            let err = SeleniumBaseError::browser_launch(
                binary.to_owned(),
                format!("the driver did not accept connections on {addr} within {timeout:?}"),
            );
            err.log_in_context("wait_for_port");
            return Err(err);
        }
        let elapsed = started.elapsed();
        let step = if elapsed < Duration::from_millis(10) {
            Duration::from_micros(500)
        } else if elapsed < Duration::from_millis(50) {
            Duration::from_millis(2)
        } else {
            Duration::from_millis(5)
        };
        tokio::time::sleep(step).await;
    }
}

/// Return the path to a chromedriver binary that matches the installed Chrome.
///
/// A chromedriver only drives the Chrome of its own major version. A driver in
/// `downloaded_drivers/` is used as it is when its version matches, or when
/// either version cannot be read. When the versions differ, the driver for the
/// installed Chrome is downloaded in its place, falling back to the latest
/// stable one, and to the old driver only when nothing could be downloaded.
async fn ensure_chromedriver_binary() -> Result<PathBuf, SeleniumBaseError> {
    let name = if cfg!(windows) {
        "chromedriver.exe"
    } else {
        "chromedriver"
    };
    let existing = PathBuf::from("downloaded_drivers").join(name);
    let browser_fut = async {
        match find_system_chrome() {
            Some(chrome) => binary_major(&chrome).await,
            None => None,
        }
    };
    let existing_fut = async {
        if path_exists_async(&existing).await {
            Some(binary_major(&existing).await)
        } else {
            None
        }
    };
    let (browser, existing_major) = tokio::join!(browser_fut, existing_fut);

    if let Some(driver_major) = existing_major
        && let Some(found) = chromedriver_fit(&existing, driver_major, browser)
    {
        return Ok(found);
    }

    // Reuse a version-matched chromedriver from CHROMEDRIVER_PATH or PATH
    // before downloading a duplicate binary over the network.
    if let Some(candidate) = find_downloaded_or_on_path_async(DriverProgram::Chromedriver).await
        && candidate != existing
    {
        let driver_major = binary_major(&candidate).await;
        if let Some(found) = chromedriver_fit(&candidate, driver_major, browser) {
            return Ok(found);
        }
    }

    let attempts: &[Option<u32>] = if browser.is_some() {
        &[browser, None]
    } else {
        &[None]
    };
    let mut last_error = None;
    for &major in attempts {
        match download_chrome_driver_for(major).await {
            Ok(path) => {
                if path_exists_async(&path).await {
                    return Ok(path);
                }
            }
            Err(error) => {
                tracing::warn!(%error, ?major, "chromedriver download failed");
                last_error = Some(error);
            }
        }
    }
    if path_exists_async(&existing).await {
        tracing::warn!("using the chromedriver on disk although its version does not match");
        return Ok(existing);
    }
    Err(last_error.unwrap_or_else(|| {
        SeleniumBaseError::browser_launch(
            "chromedriver",
            "binary not found in downloaded_drivers/ and download returned nothing",
        )
    }))
}

/// A chromedriver that is on this machine and fits Chrome `browser`, so that
/// nothing has to be downloaded.
///
/// `existing` (the one in `downloaded_drivers/`) is used when its major version
/// is the browser's or when either version cannot be read.
fn chromedriver_fit(
    existing: &Path,
    driver_major: Option<u32>,
    browser: Option<u32>,
) -> Option<PathBuf> {
    match fit(driver_major, browser) {
        Fit::Mismatch { driver, browser } => {
            tracing::warn!(
                driver,
                browser,
                path = %existing.display(),
                "chromedriver {driver} cannot drive Chrome {browser}; looking for the matching driver"
            );
            None
        }
        Fit::Matches | Fit::Unknown => Some(existing.to_path_buf()),
    }
}

#[cfg(test)]
async fn chromedriver_on_hand(existing: &Path, browser: Option<u32>) -> Option<PathBuf> {
    if path_exists_async(existing).await {
        return chromedriver_fit(existing, binary_major(existing).await, browser);
    }
    None
}

/// The program that automates a browser.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DriverProgram {
    /// `chromedriver`, for Chrome and every browser built on it that does not
    /// ship a driver of its own.
    Chromedriver,
    /// `geckodriver`, for Firefox.
    Geckodriver,
    /// `msedgedriver`, for Microsoft Edge.
    Msedgedriver,
    /// `operadriver`, legacy Opera driver binary (retained for backwards
    /// compatibility; modern Chromium-based Opera uses [`Self::Chromedriver`]).
    Operadriver,
    /// `safaridriver`, which comes with macOS.
    Safaridriver,
    /// `IEDriverServer`, for Internet Explorer on Windows.
    InternetExplorerDriver,
}

impl DriverProgram {
    /// The driver `browser` needs: geckodriver for Firefox, msedgedriver for
    /// Edge, safaridriver for Safari, `IEDriverServer` for Internet Explorer,
    /// and chromedriver for Chrome and every other Chromium-based browser
    /// (including Brave, Opera, Vivaldi, Comet, Chromium, `cft`, and `chs`).
    #[must_use]
    pub const fn for_browser(browser: Browser) -> Self {
        match browser {
            Browser::Firefox => Self::Geckodriver,
            Browser::Edge => Self::Msedgedriver,
            Browser::Safari => Self::Safaridriver,
            Browser::InternetExplorer => Self::InternetExplorerDriver,
            _ => Self::Chromedriver,
        }
    }

    /// The file names the driver goes by, most usual first.
    #[must_use]
    pub const fn executable_names(self) -> &'static [&'static str] {
        match self {
            Self::Chromedriver => &["chromedriver", "chromedriver.exe"],
            Self::Geckodriver => &["geckodriver", "geckodriver.exe"],
            Self::Msedgedriver => &["msedgedriver", "msedgedriver.exe"],
            Self::Operadriver => &["operadriver", "operadriver.exe"],
            Self::Safaridriver => &["safaridriver"],
            Self::InternetExplorerDriver => &["IEDriverServer.exe", "IEDriverServer"],
        }
    }

    /// The arguments that make the driver listen on `port`.
    ///
    /// geckodriver is also given `--websocket-port 0`, so the system picks the
    /// WebDriver BiDi port: its default, 9222, would let only one Firefox run at
    /// a time.
    #[must_use]
    pub fn port_args(self, port: u16) -> Vec<String> {
        match self {
            Self::Safaridriver => vec!["-p".to_owned(), port.to_string()],
            Self::Geckodriver => vec![
                "--port".to_owned(),
                port.to_string(),
                "--websocket-port".to_owned(),
                "0".to_owned(),
            ],
            _ => vec![format!("--port={port}")],
        }
    }

    /// Where the operating system keeps the driver, if it comes with it.
    fn system_location(self) -> Option<&'static str> {
        (self == Self::Safaridriver).then_some("/usr/bin/safaridriver")
    }
}

/// Finds a driver program: in `downloads`, then where the system keeps it, then
/// on the `PATH`.
pub(crate) fn find_driver_program(
    program: DriverProgram,
    downloads: &Path,
    is_file: &dyn Fn(&Path) -> bool,
    on_path: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    let names = program.executable_names();
    names
        .iter()
        .map(|name| downloads.join(name))
        .chain(program.system_location().map(PathBuf::from))
        .find(|path| is_file(path))
        .or_else(|| names.iter().find_map(|name| on_path(name)))
}

/// Finds a downloaded driver program: right in `downloads`, or in the newest
/// `<name>-<version>/` folder there; then on the `PATH`.
pub(crate) fn find_downloaded_or_on_path(
    program: DriverProgram,
    downloads: &Path,
    on_path: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    let names = program.executable_names();
    downloaded_driver(downloads, names[0], names)
        .or_else(|| names.iter().find_map(|name| on_path(name)))
}

/// The proxy downloads go through: the session's, when
/// [`proxy_for_driver_download`](crate::BrowserConfigBuilder::proxy_for_driver_download)
/// asks for it.
fn download_proxy(config: &BrowserConfig) -> Option<String> {
    config
        .browser
        .has(LaunchSwitch::ProxyForDriverDownload)
        .then(|| config.browser.proxy.server.clone())
        .flatten()
}

async fn find_downloaded_or_on_path_async(program: DriverProgram) -> Option<PathBuf> {
    match tokio::task::spawn_blocking(move || {
        find_downloaded_or_on_path(program, Path::new(DOWNLOADS_DIR), &|name| {
            which::which(name).ok()
        })
    })
    .await
    {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(%error, ?program, "driver discovery task failed");
            None
        }
    }
}

/// The geckodriver a Firefox session runs: one in `downloaded_drivers/`, else
/// the one on the `PATH`, else the newest release, downloaded.
///
/// One geckodriver drives a range of Firefox versions, so no version is
/// compared.
async fn ensure_geckodriver(config: &BrowserConfig) -> Result<PathBuf, SeleniumBaseError> {
    let found = find_downloaded_or_on_path_async(DriverProgram::Geckodriver).await;
    match found {
        Some(found) => Ok(found),
        None => install_geckodriver(None, download_proxy(config).as_deref()).await,
    }
}

/// The msedgedriver an Edge session runs.
///
/// msedgedriver only drives the Edge of its own major version. A version named
/// with [`driver_version`](crate::BrowserConfigBuilder::driver_version) is fetched
/// as [`install_msedgedriver`] says. Otherwise the driver in
/// `downloaded_drivers/` or on the `PATH` is used when it fits the installed
/// Edge (or when either version cannot be read), and the driver for that Edge
/// is downloaded when it does not, or when there is none; a driver that does
/// not fit is the last resort when nothing could be downloaded.
async fn ensure_msedgedriver(config: &BrowserConfig) -> Result<PathBuf, SeleniumBaseError> {
    let edge_path = match config.browser.executable_path.clone() {
        Some(path) => Some(path),
        None => locate_async(Browser::Edge).await,
    };
    let edge = match edge_path {
        Some(program) => binary_major(&program).await,
        None => None,
    };
    let proxy = download_proxy(config);
    if let Some(version) = &config.session.driver_version {
        return install_msedgedriver(version, edge, proxy.as_deref()).await;
    }
    let found = find_downloaded_or_on_path_async(DriverProgram::Msedgedriver).await;
    let stale = match found {
        Some(found) => match fit(binary_major(&found).await, edge) {
            Fit::Mismatch { driver, browser } => {
                tracing::warn!(
                    driver,
                    browser,
                    path = %found.display(),
                    "msedgedriver {driver} cannot drive Edge {browser}; fetching the matching driver"
                );
                Some(found)
            }
            _ => return Ok(found),
        },
        None => None,
    };
    match install_msedgedriver(&DriverVersion::MatchBrowser, edge, proxy.as_deref()).await {
        Ok(path) => Ok(path),
        Err(error) => match stale {
            Some(stale) => {
                tracing::warn!(%error, "using the msedgedriver found although its version does not match");
                Ok(stale)
            }
            None => Err(error),
        },
    }
}

/// Which chromedriver a session runs.
#[derive(Clone, Eq, PartialEq)]
pub(crate) enum ChromedriverPlan {
    /// The one in `downloaded_drivers/` when it fits the installed Chrome,
    /// otherwise a download for that Chrome.
    Default,
    /// Any chromedriver already in `downloaded_drivers/` or on the `PATH`; the
    /// one for the installed Chrome is downloaded only when there is none
    /// (`--driver-version=keep`).
    Keep {
        /// The browser whose version a download follows; the installed Chrome
        /// when unset.
        browser: Option<PathBuf>,
        /// The proxy to download through.
        proxy: Option<String>,
    },
    /// The build `version` names, downloaded when it is not on disk.
    Pinned {
        /// Which build.
        version: DriverVersion,
        /// The browser whose version [`DriverVersion::MatchBrowser`] follows;
        /// the installed Chrome when unset.
        browser: Option<PathBuf>,
        /// The proxy to download through.
        proxy: Option<String>,
    },
}

// By hand: the proxy may carry a password.
impl std::fmt::Debug for ChromedriverPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Default => f.write_str("Default"),
            Self::Keep { browser, proxy } => f
                .debug_struct("Keep")
                .field("browser", browser)
                .field("proxy", &proxy.as_ref().map(|_| "<redacted>"))
                .finish(),
            Self::Pinned {
                version,
                browser,
                proxy,
            } => f
                .debug_struct("Pinned")
                .field("version", version)
                .field("browser", browser)
                .field("proxy", &proxy.as_ref().map(|_| "<redacted>"))
                .finish(),
        }
    }
}

/// Which chromedriver `config` calls for.
///
/// A driver version named with
/// [`driver_version`](crate::BrowserConfigBuilder::driver_version) is pinned. Brave,
/// Comet, Opera, Vivaldi, Chrome for Testing and `chrome-headless-shell` follow the
/// version of their own program, since the Chrome that is installed is not the browser
/// they run. A proxy for downloads
/// ([`proxy_for_driver_download`](crate::BrowserConfigBuilder::proxy_for_driver_download))
/// also needs a download of our own, to put the proxy in front of it.
pub(crate) fn chromedriver_plan(config: &BrowserConfig) -> ChromedriverPlan {
    let proxy = download_proxy(config);
    let runs_its_own_browser = matches!(
        config.browser.kind,
        Browser::Brave
            | Browser::Comet
            | Browser::Opera
            | Browser::Vivaldi
            | Browser::ChromeForTesting
            | Browser::ChromeHeadlessShell
    );
    let version = config.session.driver_version.clone().or_else(|| {
        (runs_its_own_browser || proxy.is_some()).then_some(DriverVersion::MatchBrowser)
    });
    match version {
        None => ChromedriverPlan::Default,
        Some(DriverVersion::Keep) => ChromedriverPlan::Keep {
            browser: config.browser.executable_path.clone(),
            proxy,
        },
        Some(version) => ChromedriverPlan::Pinned {
            version,
            browser: config.browser.executable_path.clone(),
            proxy,
        },
    }
}

/// The chromedriver already in `downloaded_drivers/` or on the `PATH`, else the
/// one for the installed Chrome (or `browser`), downloaded.
async fn keep_chromedriver(
    kind: Browser,
    browser: Option<PathBuf>,
    proxy: Option<&str>,
) -> Result<PathBuf, SeleniumBaseError> {
    let found = find_downloaded_or_on_path_async(DriverProgram::Chromedriver).await;
    if let Some(found) = found {
        return Ok(found);
    }
    let program = browser.or_else(find_system_chrome);
    let major = match &program {
        Some(program) => binary_major_for(program, kind).await,
        None => None,
    };
    install_chromedriver(&DriverVersion::MatchBrowser, major, proxy).await
}

/// Auto-patches a Chromium-family WebDriver binary (`chromedriver` or
/// `msedgedriver`) when UC or CDP mode is enabled, scrubbing `$cdc_` and
/// related automation markers. Failures are logged and non-fatal so sessions
/// degrade cleanly to the unpatched binary.
async fn maybe_patch_driver(config: &BrowserConfig, program: DriverProgram, binary: &Path) {
    if !matches!(
        program,
        DriverProgram::Chromedriver | DriverProgram::Msedgedriver
    ) {
        return;
    }
    if !(config.is_uc_enabled()
        || config.session.driver_mode() == crate::base::config::DriverMode::Cdp)
    {
        return;
    }
    let driver_name = program.executable_names()[0];
    let patch_path = binary.to_path_buf();
    match tokio::task::spawn_blocking(move || {
        let patcher = crate::undetected::patcher::ChromedriverPatcher::new(&patch_path);
        match patcher.needs_patch() {
            Ok(true) => patcher
                .patch(crate::undetected::patcher::EnginePatch::all())
                .map(Some),
            Ok(false) => Ok(None),
            Err(err) => Err(err),
        }
    })
    .await
    {
        Ok(Ok(Some(_))) => {
            tracing::info!(
                driver = driver_name,
                path = %binary.display(),
                "auto-patched driver for stealth mode"
            );
        }
        Ok(Ok(None)) => {}
        Ok(Err(err)) => {
            tracing::warn!(
                driver = driver_name,
                error = %err,
                "auto-patching driver for stealth mode failed; continuing with unpatched binary"
            );
        }
        Err(err) => {
            tracing::warn!(
                driver = driver_name,
                error = %err,
                "auto-patching driver task failed; continuing with unpatched binary"
            );
        }
    }
}

/// Starts the driver `config.browser.kind` needs on a free port.
///
/// Chromedriver is the one in `downloaded_drivers/` or a download, as
/// `chromedriver_plan` says (used for Chrome, Chromium, Brave, Opera, Vivaldi,
/// Comet, `cft`, and `chs`). geckodriver (Firefox) and msedgedriver (Edge)
/// are looked for in `downloaded_drivers/` and on the `PATH`, and downloaded
/// when missing; msedgedriver is also replaced when it does not fit the
/// installed Edge, and both chromedriver and msedgedriver are auto-patched in
/// UC/CDP mode. safaridriver and IEDriverServer are only looked
/// for, in `downloaded_drivers/`, where the system keeps them, and on the
/// `PATH`; nothing is downloaded for them. `display` is the X display (such as
/// `:99`) the browser opens its window on.
///
/// # Errors
///
/// Returns an error that names the driver when it cannot be found, or when it
/// does not start.
pub async fn launch_driver_for(
    config: &BrowserConfig,
    display: Option<&str>,
) -> Result<DriverProcess, SeleniumBaseError> {
    let program = DriverProgram::for_browser(config.browser.kind);
    if program == DriverProgram::Chromedriver {
        let binary = match chromedriver_plan(config) {
            ChromedriverPlan::Default => ensure_chromedriver_binary().await?,
            ChromedriverPlan::Keep { browser, proxy } => {
                keep_chromedriver(config.browser.kind, browser, proxy.as_deref()).await?
            }
            ChromedriverPlan::Pinned {
                version,
                browser,
                proxy,
            } => {
                let program = match browser {
                    Some(path) => Some(path),
                    None => match tokio::task::spawn_blocking(find_system_chrome).await {
                        Ok(found) => found,
                        Err(error) => {
                            tracing::warn!(%error, "blocking system chrome lookup task failed");
                            None
                        }
                    },
                };
                let major = match &program {
                    Some(program) => binary_major_for(program, config.browser.kind).await,
                    None => None,
                };
                install_chromedriver(&version, major, proxy.as_deref()).await?
            }
        };
        maybe_patch_driver(config, program, &binary).await;
        return launch_chromedriver_at(&binary, display).await;
    }
    let binary = match program {
        DriverProgram::Geckodriver => ensure_geckodriver(config).await?,
        DriverProgram::Msedgedriver => ensure_msedgedriver(config).await?,
        _ => {
            let name = program.executable_names()[0];
            let found = tokio::task::spawn_blocking(move || {
                find_driver_program(
                    program,
                    Path::new(DOWNLOADS_DIR),
                    &|path| path.is_file(),
                    &|name| which::which(name).ok(),
                )
            })
            .await
            .map_err(|err| {
                SeleniumBaseError::new(
                    ErrorKind::BrowserLaunch {
                        binary: name.to_owned(),
                        reason: "driver lookup task failed".to_owned(),
                    },
                    err,
                )
            })?;
            found.ok_or_else(|| {
                SeleniumBaseError::browser_launch(
                    name,
                    format!(
                        "{name} was not found in {DOWNLOADS_DIR}/, where the system keeps it, \
                         or on the PATH; put it in one of them, or start it and name its URL \
                         with BrowserConfigBuilder::webdriver_url"
                    ),
                )
            })?
        }
    };
    maybe_patch_driver(config, program, &binary).await;
    launch_driver_binary(&binary, |port| program.port_args(port), display).await
}

/// Starts `binary` with the arguments `args` gives for a free port, and waits
/// until it accepts connections.
///
/// The driver and the browser it starts get the [`OrphanGuard`], and the
/// repairs of [`launch_chromedriver`] apply: on macOS a driver the system kills
/// as it starts is signed again and started once more.
async fn launch_driver_binary(
    binary: &Path,
    args: impl Fn(u16) -> Vec<String>,
    display: Option<&str>,
) -> Result<DriverProcess, SeleniumBaseError> {
    let port = find_free_port()?;
    let url = format!("http://127.0.0.1:{port}");
    let binary_str = binary.display().to_string();
    let arguments = args(port);
    let guard = OrphanGuard::start();
    let group = guard.process_group();
    let make_config = || {
        let binary = binary.to_path_buf();
        let arguments = arguments.clone();
        let display = display.map(str::to_owned);
        (binary, move |command: &mut std::process::Command| {
            command
                .args(&arguments)
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if let Some(display) = &display {
                command.env("DISPLAY", display);
            }
            group.enroll(command);
        })
    };
    let (spawn_path, configure) = make_config();
    let mut child = spawn_repairing_async(spawn_path, configure).await?;
    let mut repaired = false;
    loop {
        match wait_for_port(port, Duration::from_secs(15), &binary_str, &mut child).await? {
            Waited::Ready => break,
            Waited::Exited(status)
                if cfg!(target_os = "macos") && !repaired && killed_by_the_system(status) =>
            {
                repaired = true;
                make_runnable_async(binary.to_path_buf(), CodeSignature::Resign).await?;
                let (spawn_path, configure) = make_config();
                child = spawn_repairing_async(spawn_path, configure).await?;
            }
            Waited::Exited(status) => {
                return Err(SeleniumBaseError::browser_launch(
                    binary_str,
                    format!("the driver exited as it started ({status})"),
                ));
            }
        }
    }
    Ok({
        let pid = child.id();
        DriverProcess {
            url,
            child: Some(child),
            pid,
            _guard: guard,
        }
    })
}

#[cfg(test)]
mod driver_program_tests {
    use super::*;

    #[test]
    fn each_browser_gets_its_own_driver() {
        for (browser, program) in [
            (Browser::Chrome, DriverProgram::Chromedriver),
            (Browser::Chromium, DriverProgram::Chromedriver),
            (Browser::Firefox, DriverProgram::Geckodriver),
            (Browser::Edge, DriverProgram::Msedgedriver),
            (Browser::Brave, DriverProgram::Chromedriver),
            (Browser::Comet, DriverProgram::Chromedriver),
            (Browser::Vivaldi, DriverProgram::Chromedriver),
            (Browser::ChromeForTesting, DriverProgram::Chromedriver),
            (Browser::ChromeHeadlessShell, DriverProgram::Chromedriver),
            (Browser::Opera, DriverProgram::Chromedriver),
            (Browser::Safari, DriverProgram::Safaridriver),
            (
                Browser::InternetExplorer,
                DriverProgram::InternetExplorerDriver,
            ),
        ] {
            assert_eq!(DriverProgram::for_browser(browser), program, "{browser}");
        }
    }

    #[test]
    fn a_plain_session_keeps_the_default_driver() {
        assert_eq!(
            chromedriver_plan(&BrowserConfig::default()),
            ChromedriverPlan::Default
        );
        // A proxy alone changes nothing: it is for the session, not the download.
        let proxied = BrowserConfig::builder()
            .proxy("u:p@proxy.test:8080")
            .build()
            .expect("a valid config");
        assert_eq!(chromedriver_plan(&proxied), ChromedriverPlan::Default);
        // The switch with no proxy to use changes nothing either.
        let switch_only = BrowserConfig::builder()
            .proxy_for_driver_download(true)
            .build()
            .expect("a valid config");
        assert_eq!(chromedriver_plan(&switch_only), ChromedriverPlan::Default);
    }

    #[test]
    fn a_driver_version_pins_the_driver() {
        let config = BrowserConfig::builder()
            .driver_version("126".parse().expect("parse value"))
            .build()
            .expect("a valid config");
        assert_eq!(
            chromedriver_plan(&config),
            ChromedriverPlan::Pinned {
                version: DriverVersion::Milestone(126),
                browser: None,
                proxy: None,
            }
        );
    }

    #[test]
    fn browsers_with_their_own_program_follow_the_version_of_that_program() {
        for browser in [
            Browser::Brave,
            Browser::Comet,
            Browser::Opera,
            Browser::Vivaldi,
            Browser::ChromeForTesting,
            Browser::ChromeHeadlessShell,
        ] {
            let config = BrowserConfig::builder()
                .browser(browser)
                .browser_binary_path("/opt/browser/program")
                .build()
                .expect("a valid config");
            assert_eq!(
                chromedriver_plan(&config),
                ChromedriverPlan::Pinned {
                    version: DriverVersion::MatchBrowser,
                    browser: Some("/opt/browser/program".into()),
                    proxy: None,
                },
                "{browser}"
            );
        }
        // An explicit version still wins.
        let pinned = BrowserConfig::builder()
            .browser(Browser::Brave)
            .driver_version(DriverVersion::Milestone(120))
            .build()
            .expect("a valid config");
        assert!(matches!(
            chromedriver_plan(&pinned),
            ChromedriverPlan::Pinned {
                version: DriverVersion::Milestone(120),
                ..
            }
        ));
    }

    #[test]
    fn the_session_proxy_is_used_for_downloads_only_when_asked_and_never_printed() {
        let config = BrowserConfig::builder()
            .proxy("user:hunter2@proxy.test:8080")
            .proxy_for_driver_download(true)
            .build()
            .expect("a valid config");
        let plan = chromedriver_plan(&config);
        assert_eq!(
            plan,
            ChromedriverPlan::Pinned {
                version: DriverVersion::MatchBrowser,
                browser: None,
                proxy: Some("user:hunter2@proxy.test:8080".into()),
            }
        );
        let shown = format!("{plan:?}");
        assert!(!shown.contains("hunter2"), "{shown}");
    }

    #[test]
    fn the_port_is_given_the_way_each_driver_takes_it() {
        assert_eq!(DriverProgram::Safaridriver.port_args(4723), ["-p", "4723"]);
        assert_eq!(DriverProgram::Operadriver.port_args(9515), ["--port=9515"]);
        assert_eq!(
            DriverProgram::InternetExplorerDriver.port_args(1),
            ["--port=1"]
        );
        assert_eq!(DriverProgram::Msedgedriver.port_args(9515), ["--port=9515"]);
        // geckodriver takes the port as a separate word, and its BiDi port is
        // left to the system so two Firefox sessions can run at once.
        assert_eq!(
            DriverProgram::Geckodriver.port_args(4444),
            ["--port", "4444", "--websocket-port", "0"]
        );
    }

    #[test]
    fn firefox_and_edge_drivers_go_by_their_own_names() {
        assert_eq!(
            DriverProgram::Geckodriver.executable_names(),
            ["geckodriver", "geckodriver.exe"]
        );
        assert_eq!(
            DriverProgram::Msedgedriver.executable_names(),
            ["msedgedriver", "msedgedriver.exe"]
        );
    }

    #[test]
    fn a_downloaded_driver_wins_over_the_path() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let on_path = |name: &str| {
            (name == "geckodriver").then(|| PathBuf::from("/opt/homebrew/bin/geckodriver"))
        };
        // Nothing downloaded: the PATH answers.
        assert_eq!(
            find_downloaded_or_on_path(DriverProgram::Geckodriver, dir.path(), &on_path),
            Some("/opt/homebrew/bin/geckodriver".into())
        );
        assert_eq!(
            find_downloaded_or_on_path(DriverProgram::Msedgedriver, dir.path(), &on_path),
            None
        );
        // A download in its versioned folder wins.
        let folder = dir.path().join("geckodriver-v0.37.1");
        std::fs::create_dir_all(&folder).expect("create directory");
        std::fs::write(folder.join("geckodriver"), b"x").expect("write test file");
        assert_eq!(
            find_downloaded_or_on_path(DriverProgram::Geckodriver, dir.path(), &on_path),
            Some(folder.join("geckodriver"))
        );
    }

    #[test]
    fn the_download_proxy_is_the_session_proxy_only_when_asked() {
        let proxied = BrowserConfig::builder()
            .proxy("u:p@proxy.test:8080")
            .build()
            .expect("a valid config");
        assert_eq!(download_proxy(&proxied), None);
        let asked = proxied
            .into_builder()
            .proxy_for_driver_download(true)
            .build()
            .expect("a valid config");
        assert_eq!(
            download_proxy(&asked).as_deref(),
            Some("u:p@proxy.test:8080")
        );
    }

    #[test]
    fn keep_and_previous_are_planned_without_a_pin_for_keep() {
        let keep = BrowserConfig::builder()
            .driver_version(DriverVersion::Keep)
            .build()
            .expect("a valid config");
        assert_eq!(
            chromedriver_plan(&keep),
            ChromedriverPlan::Keep {
                browser: None,
                proxy: None
            }
        );
        let named = keep
            .into_builder()
            .browser_binary_path("/opt/chrome/chrome")
            .proxy("u:p@proxy.test:8080")
            .proxy_for_driver_download(true)
            .build()
            .expect("a valid config");
        let plan = chromedriver_plan(&named);
        assert_eq!(
            plan,
            ChromedriverPlan::Keep {
                browser: Some("/opt/chrome/chrome".into()),
                proxy: Some("u:p@proxy.test:8080".into())
            }
        );
        assert!(!format!("{plan:?}").contains("proxy.test"), "{plan:?}");

        let previous = BrowserConfig::builder()
            .driver_version(DriverVersion::Previous)
            .build()
            .expect("a valid config");
        assert_eq!(
            chromedriver_plan(&previous),
            ChromedriverPlan::Pinned {
                version: DriverVersion::Previous,
                browser: None,
                proxy: None
            }
        );
    }

    #[test]
    fn the_remote_debugger_keeps_a_free_port_and_moves_only_the_default_one() {
        // A free port is kept, whoever asked for it.
        assert_eq!(
            choose_debug_port(9222, DebugPortFallback::ExactOnly, |_| true, || Ok(1))
                .expect("choose debug port should succeed"),
            9222
        );
        // The default port gives way to another.
        assert_eq!(
            choose_debug_port(
                9222,
                DebugPortFallback::AllowEphemeral,
                |_| false,
                || Ok(40000)
            )
            .expect("choose debug port should succeed"),
            40000
        );
        // A named port that is busy is an error, and nothing else is asked.
        let error = choose_debug_port(
            9333,
            DebugPortFallback::ExactOnly,
            |_| false,
            || panic!("no other port may be picked"),
        )
        .expect_err("choose debug port should fail")
        .to_string();
        assert!(error.contains("port 9333 is already in use"), "{error}");
    }

    #[test]
    fn a_port_somebody_listens_on_is_not_free() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test TCP listener");
        let busy = listener
            .local_addr()
            .expect("read local socket address")
            .port();
        assert!(!port_is_free(busy));
        drop(listener);
        // Not checked once the listener is gone: another test may take the port.
        assert!(find_free_port().is_ok());
        // `find_free_port` asks the system for a port, so there is always one.
    }

    /// A stand-in for a program: a shell script that runs `body`, started once
    /// with `--warm` first, since macOS delays the first run of a new file.
    #[cfg(unix)]
    fn stand_in(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        std::fs::create_dir_all(dir).expect("create directory");
        let path = dir.join(name);
        std::fs::write(
            &path,
            format!("#!/bin/sh\n[ \"$1\" = \"--warm\" ] && exit 0\n{body}\n"),
        )
        .expect("write test file");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("set file permissions");
        let _ = std::process::Command::new(&path).arg("--warm").output();
        path
    }

    /// A chromedriver for Chrome `version`, in the folder `dir`.
    #[cfg(unix)]
    fn driver_in(dir: &Path, version: &str) -> PathBuf {
        stand_in(
            dir,
            "chromedriver",
            &format!("echo 'ChromeDriver {version} (stand-in)'"),
        )
    }

    #[tokio::test]
    async fn a_downloaded_driver_is_used_when_it_fits_and_otherwise_nothing_is_on_hand() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let missing = dir.path().join("downloaded_drivers").join("chromedriver");
        assert_eq!(chromedriver_on_hand(&missing, Some(155)).await, None);
        #[cfg(unix)]
        {
            let existing = driver_in(&dir.path().join("downloaded_drivers"), "155.0.8059.40");
            assert_eq!(
                chromedriver_on_hand(&existing, Some(155)).await,
                Some(existing)
            );
            let stale = driver_in(&dir.path().join("stale"), "151.0.7922.71");
            assert_eq!(chromedriver_on_hand(&stale, Some(155)).await, None);
        }
    }

    #[test]
    fn a_download_wins_over_the_system_copy_and_the_path_is_last() {
        let downloads = Path::new("/d");
        let on_path =
            |name: &str| (name == "operadriver").then(|| PathBuf::from("/bin/operadriver"));
        let has = |wanted: &'static str| move |path: &Path| path == Path::new(wanted);

        assert_eq!(
            find_driver_program(
                DriverProgram::Operadriver,
                downloads,
                &has("/d/operadriver"),
                &on_path
            ),
            Some("/d/operadriver".into())
        );
        assert_eq!(
            find_driver_program(DriverProgram::Operadriver, downloads, &|_| false, &on_path),
            Some("/bin/operadriver".into())
        );
        // safaridriver is where macOS keeps it.
        assert_eq!(
            find_driver_program(
                DriverProgram::Safaridriver,
                downloads,
                &has("/usr/bin/safaridriver"),
                &|_| None
            ),
            Some("/usr/bin/safaridriver".into())
        );
        assert_eq!(
            find_driver_program(
                DriverProgram::InternetExplorerDriver,
                downloads,
                &|_| false,
                &|_| None
            ),
            None
        );
    }

    #[tokio::test]
    async fn a_driver_that_cannot_be_found_is_an_error_that_names_it() {
        let missing_ie_program = DriverProgram::InternetExplorerDriver;
        if let Ok(found) = which::which(missing_ie_program.executable_names()[0]) {
            assert!(found.exists(), "discovered IEDriverServer should exist");
            assert_eq!(
                find_driver_program(
                    missing_ie_program,
                    Path::new("/nonexistent-downloads"),
                    &|_| false,
                    &|_| None,
                ),
                None
            );
        } else {
            let config = BrowserConfig::builder()
                .browser(Browser::InternetExplorer)
                .build()
                .expect("a valid config");
            let Err(error) = launch_driver_for(&config, None).await else {
                panic!("IEDriverServer was found where none should be");
            };
            let text = error.to_string();
            assert!(text.contains("IEDriverServer"), "{text}");
            assert!(
                text.contains("BrowserConfigBuilder::webdriver_url"),
                "{text}"
            );
        }
    }

    #[tokio::test]
    async fn uc_or_cdp_mode_auto_patches_chromedriver_and_msedgedriver_only() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let make_driver = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(
                &path,
                b"window.cdc_abcdef1234567890abcdef_Array = window.Array;",
            )
            .expect("write test file");
            path
        };

        let edge_uc = BrowserConfig::builder()
            .browser(Browser::Edge)
            .mode(crate::base::config::DriverMode::Uc)
            .build()
            .expect("valid edge uc config");
        let edge_driver = make_driver("msedgedriver");
        maybe_patch_driver(&edge_uc, DriverProgram::Msedgedriver, &edge_driver).await;
        assert!(
            !crate::undetected::patcher::ChromedriverPatcher::new(&edge_driver)
                .needs_patch()
                .expect("inspect patched msedgedriver"),
            "msedgedriver should be auto-patched in UC mode"
        );

        let edge_cdp = BrowserConfig::builder()
            .browser(Browser::Edge)
            .mode(crate::base::config::DriverMode::Cdp)
            .build()
            .expect("valid edge cdp config");
        let edge_cdp_driver = make_driver("msedgedriver-cdp");
        maybe_patch_driver(&edge_cdp, DriverProgram::Msedgedriver, &edge_cdp_driver).await;
        assert!(
            !crate::undetected::patcher::ChromedriverPatcher::new(&edge_cdp_driver)
                .needs_patch()
                .expect("inspect patched msedgedriver in CDP mode"),
            "msedgedriver should be auto-patched in CDP mode"
        );

        let edge_plain = BrowserConfig::builder()
            .browser(Browser::Edge)
            .build()
            .expect("valid plain edge config");
        let untouched_edge = make_driver("msedgedriver-plain");
        maybe_patch_driver(&edge_plain, DriverProgram::Msedgedriver, &untouched_edge).await;
        assert!(
            crate::undetected::patcher::ChromedriverPatcher::new(&untouched_edge)
                .needs_patch()
                .expect("inspect unpatched msedgedriver"),
            "plain WebDriver mode must not patch msedgedriver"
        );

        let gecko_driver = make_driver("geckodriver");
        maybe_patch_driver(&edge_uc, DriverProgram::Geckodriver, &gecko_driver).await;
        assert!(
            crate::undetected::patcher::ChromedriverPatcher::new(&gecko_driver)
                .needs_patch()
                .expect("inspect untouched geckodriver"),
            "geckodriver must never be patched by ChromedriverPatcher"
        );
    }

    #[test]
    fn launch_chromedriver_at_port_rejects_busy_explicit_port() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test TCP listener");
        let busy_port = listener
            .local_addr()
            .expect("read local socket address")
            .port();
        let err =
            launch_chromedriver_at_port(Path::new("/nonexistent/chromedriver"), busy_port, None)
                .expect_err("launch chromedriver at port should fail");
        assert!(
            matches!(err.kind(), ErrorKind::InvalidConfig(_)),
            "expected ErrorKind::InvalidConfig for busy explicit port, got {err:?}"
        );
        assert!(
            err.to_string()
                .contains(&format!("port {busy_port} is already in use")),
            "{err}"
        );
    }

    #[test]
    fn launch_chromedriver_at_port_zero_picks_ephemeral_port() {
        let chosen = resolve_chromedriver_port(0).expect("ephemeral port should resolve");
        assert_ne!(chosen, 0, "ephemeral port must be non-zero");

        // With `preferred_port == 0`, port resolution succeeds and launch reaches
        // binary spawn (returning BrowserLaunch for a missing path rather than
        // InvalidConfig).
        let err = launch_chromedriver_at_port(
            Path::new("/nonexistent/chromedriver-port-zero-test"),
            0,
            None,
        )
        .expect_err("launch chromedriver at port should fail");
        assert!(
            matches!(err.kind(), ErrorKind::BrowserLaunch { .. }),
            "expected ErrorKind::BrowserLaunch after ephemeral port allocation, got {err:?}"
        );
    }
}
