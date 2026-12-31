//! Describing and starting a Chrome process with a DevTools endpoint.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::time::Instant;

use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::{Child, ChildStderr, Command};
use tokio::sync::oneshot;

use crate::base::binaries::Platform;
use crate::base::virtual_display::{self, BrowserWindow, XvfbProcess};
use crate::common::orphan_guard::OrphanGuard;
use crate::error::{ErrorKind, SeleniumBaseError};

mod bridge;
mod extensions;
mod layers;
pub(super) mod options;
mod prefs;
mod switches;
pub(super) mod types;

#[cfg(test)]
use extensions::crx_zip_payload;
use extensions::unpack_extension_archives;
pub use options::{LaunchOptions, LaunchOptionsBuilder};
#[cfg(test)]
use prefs::parse_version;
#[cfg(test)]
pub(crate) use prefs::write_preferences;
pub(crate) use prefs::{ProfileOwnership, write_profile_preferences};
use prefs::{
    advertised_endpoint, default_profile_preferences_bytes, parse_devtools_stderr_line,
    parse_endpoint,
};
#[cfg(test)]
mod tests;
pub(crate) use types::DEFAULT_STARTUP_TIMEOUT;
pub use types::{Proxy, WorkerOverrides};
use types::{STARTUP_POLL_INTERVAL, VERSION_PROBE_TIMEOUT};

/// Guards a spawned browser without Tokio `kill_on_drop` until handed to `BrowserCore`.
#[derive(Debug)]
pub(crate) struct LaunchChild(Option<Child>);

impl LaunchChild {
    pub(crate) fn take(&mut self) -> Option<Child> {
        self.0.take()
    }
}

impl Drop for LaunchChild {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take()
            && let Err(error) = child.start_kill()
        {
            tracing::debug!(%error, "CDP browser start_kill failed during launch cleanup");
        }
    }
}

/// A running browser and the DevTools endpoint it published.
pub(crate) struct LaunchedBrowser {
    pub(crate) binary: PathBuf,
    pub(crate) child: LaunchChild,
    pub(crate) port: u16,
    pub(crate) ws_url: String,
    /// Keeps a throwaway profile alive until the browser is dropped.
    pub(crate) profile: Option<TempDir>,
    /// Ends the browser if this program ends without closing it.
    pub(crate) guard: OrphanGuard,
    /// The virtual screen the browser's window is on, when one was started.
    pub(crate) display: Option<XvfbProcess>,
    /// Unpacked directories produced from `LaunchOptions::extension_archives`.
    pub(crate) unpacked_extensions: Vec<PathBuf>,
}

/// Starts the virtual screen the options ask for, where it can run: a headed
/// browser on Linux. Anywhere else the request is left out, and says so.
async fn start_virtual_display(
    options: &LaunchOptions,
) -> Result<Option<XvfbProcess>, SeleniumBaseError> {
    let Some(screen) = options.virtual_display else {
        return Ok(None);
    };
    if !virtual_display::wanted(
        Some(screen),
        BrowserWindow::from_headless(options.is_headless()),
        Platform::current(),
    ) {
        tracing::debug!("no virtual display is started: it needs a headed browser on Linux");
        return Ok(None);
    }
    tokio::task::spawn_blocking(move || XvfbProcess::start(screen))
        .await
        .map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::BrowserLaunch {
                    binary: "Xvfb".to_owned(),
                    reason: format!("Xvfb launcher task failed: {error:#}"),
                },
                error,
            )
        })?
        .map(Some)
}

/// Starts the browser and waits for it to publish its DevTools endpoint.
///
/// Chrome writes the chosen port and browser WebSocket path to
/// `DevToolsActivePort` inside the profile directory, which is more reliable
/// than parsing its log output.
async fn prepare_launch_profile(
    options: &LaunchOptions,
    binary_name: &str,
) -> Result<(PathBuf, Option<tempfile::TempDir>), SeleniumBaseError> {
    let (profile_dir, profile) = if let Some(dir) = &options.user_data_dir {
        (dir.clone(), None)
    } else {
        let tmp = tempfile::Builder::new().prefix("sb-cdp-").tempdir()?;
        (tmp.path().to_path_buf(), Some(tmp))
    };
    let ownership = if profile.is_some() {
        ProfileOwnership::ManagedTemp
    } else {
        ProfileOwnership::CallerOwned
    };
    if ownership == ProfileOwnership::ManagedTemp && options.prefs.is_empty() {
        let dir = profile_dir.join("Default");
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::write(dir.join("Preferences"), default_profile_preferences_bytes()).await?;
        return Ok((profile_dir, profile));
    }
    let prefs_dir = profile_dir.clone();
    let prefs = options.prefs.clone();
    let prefs_binary = binary_name.to_owned();
    tokio::task::spawn_blocking(move || write_profile_preferences(&prefs_dir, ownership, &prefs))
        .await
        .map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::BrowserLaunch {
                    binary: prefs_binary,
                    reason: format!("writing profile preferences failed: {error:#}"),
                },
                error,
            )
        })??;
    Ok((profile_dir, profile))
}

fn fixed_port_probe(
    fixed_port: Option<u16>,
    binary_name: &str,
) -> Result<Option<reqwest::Client>, SeleniumBaseError> {
    let Some(port) = fixed_port else {
        return Ok(None);
    };
    std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).map_err(|error| {
        SeleniumBaseError::new(
            ErrorKind::BrowserLaunch {
                binary: binary_name.to_owned(),
                reason: format!("the DevTools port {port} on 127.0.0.1 is not free: {error:#}"),
            },
            error,
        )
    })?;
    crate::install_tls_provider();
    let client = reqwest::Client::builder()
        .timeout(VERSION_PROBE_TIMEOUT)
        .build()
        .map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::BrowserLaunch {
                    binary: binary_name.to_owned(),
                    reason: format!("could not build DevTools probe client: {error:#}"),
                },
                error,
            )
        })?;
    Ok(Some(client))
}

async fn unpack_extensions_for_launch(
    options: &LaunchOptions,
    profile_dir: &Path,
    binary_name: &str,
) -> Result<Vec<PathBuf>, SeleniumBaseError> {
    if options.extension_archives.is_empty() {
        return Ok(Vec::new());
    }
    let archives = options.extension_archives.clone();
    let target_profile = profile_dir.to_path_buf();
    let ext_binary = binary_name.to_owned();
    tokio::task::spawn_blocking(move || unpack_extension_archives(&archives, &target_profile))
        .await
        .map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::BrowserLaunch {
                    binary: ext_binary,
                    reason: format!("unpacking extension archives failed: {error:#}"),
                },
                error,
            )
        })?
}

fn spawn_browser_child(
    binary: &Path,
    binary_name: &str,
    options: &LaunchOptions,
    profile_dir: &Path,
    display: Option<&XvfbProcess>,
    guard: &OrphanGuard,
) -> Result<LaunchChild, SeleniumBaseError> {
    let mut command = Command::new(binary);
    command
        .args(options.browser_args(profile_dir))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(display) = display {
        command.env("DISPLAY", display.display());
    }
    guard.enroll_tokio(&mut command);
    command
        .spawn()
        .map(|child| LaunchChild(Some(child)))
        .map_err(|e| {
            SeleniumBaseError::new(
                ErrorKind::BrowserLaunch {
                    binary: binary_name.to_owned(),
                    reason: format!("failed to spawn browser process: {e:#}"),
                },
                e,
            )
        })
}

pub(crate) async fn launch(options: &LaunchOptions) -> Result<LaunchedBrowser, SeleniumBaseError> {
    let source = options.source.clone();
    let binary = tokio::task::spawn_blocking(move || source.resolve_binary())
        .await
        .map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::BrowserLaunch {
                    binary: "browser".to_owned(),
                    reason: format!("resolving browser binary failed: {error:#}"),
                },
                error,
            )
        })??;
    let binary_name = binary.display().to_string();
    let (profile_dir, profile) = prepare_launch_profile(options, &binary_name).await?;
    let unpacked_extensions =
        unpack_extensions_for_launch(options, &profile_dir, &binary_name).await?;
    let endpoint_file = profile_dir.join("DevToolsActivePort");
    // A reused profile can hold a stale endpoint file from an earlier run; a
    // brand-new throwaway profile cannot.
    if profile.is_none() {
        match tokio::fs::remove_file(&endpoint_file).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::debug!(
                    path = %endpoint_file.display(),
                    %error,
                    "could not remove stale DevToolsActivePort before launch"
                );
            }
        }
    }
    // Chrome writes `DevToolsActivePort` only for a port it picks itself; on a
    // fixed port the endpoint is read from `/json/version` instead, so that
    // port must not already belong to another program's endpoint.
    let fixed_port = (options.debugging_port != 0).then_some(options.debugging_port);
    let probe = fixed_port_probe(fixed_port, &binary_name)?;

    // A headed browser on a virtual screen, where the machine has none.
    let display = start_virtual_display(options).await?;

    let guard = OrphanGuard::start();
    let mut child_guard = spawn_browser_child(
        &binary,
        &binary_name,
        options,
        &profile_dir,
        display.as_ref(),
        &guard,
    )?;
    let Some(child) = child_guard.0.as_mut() else {
        return Err(SeleniumBaseError::browser_launch(
            binary_name,
            "spawned browser process handle unexpectedly absent",
        ));
    };
    let stderr_rx = child
        .stderr
        .take()
        .map(|stderr| watch_stderr_endpoint(stderr, fixed_port));

    let (port, path) = wait_for_devtools_endpoint(
        child,
        &binary_name,
        options.startup_timeout,
        fixed_port,
        probe.as_ref(),
        &endpoint_file,
        stderr_rx,
    )
    .await?;
    Ok(LaunchedBrowser {
        binary,
        child: child_guard,
        port,
        ws_url: format!("ws://127.0.0.1:{port}{path}"),
        profile,
        guard,
        display,
        unpacked_extensions,
    })
}

/// Watches Chrome's piped `stderr` for the immediate `DevTools listening on ws://...`
/// announcement, then drains the pipe to EOF so the child never blocks on a full buffer.
fn watch_stderr_endpoint(
    stderr: ChildStderr,
    fixed_port: Option<u16>,
) -> oneshot::Receiver<(u16, String)> {
    let (tx, rx) = oneshot::channel();
    tokio::spawn(async move {
        let mut reader = BufReader::new(stderr);
        let mut line = String::with_capacity(256);
        let mut sender = Some(tx);
        loop {
            line.clear();
            match reader.read_line(&mut line).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if let Some((port, path)) = parse_devtools_stderr_line(&line)
                        && fixed_port.is_none_or(|expected| expected == port)
                        && let Some(tx) = sender.take()
                    {
                        if tx.send((port, path)).is_err() {
                            tracing::trace!(
                                "DevTools endpoint already resolved before stderr line"
                            );
                        }
                        if let Err(error) =
                            tokio::io::copy(&mut reader, &mut tokio::io::sink()).await
                        {
                            tracing::trace!(%error, "Chrome stderr drain ended");
                        }
                        break;
                    }
                }
            }
        }
    });
    rx
}

fn startup_timeout_error(
    child: &mut Child,
    binary_name: &str,
    startup_timeout: std::time::Duration,
) -> SeleniumBaseError {
    let _ = child.start_kill();
    SeleniumBaseError::browser_launch(
        binary_name,
        format!("no DevTools endpoint appeared within {startup_timeout:?}"),
    )
}

/// Races Chrome's immediate `stderr` endpoint line against `DevToolsActivePort`
/// (or `/json/version` on a fixed port) until an endpoint is published.
async fn wait_for_devtools_endpoint(
    child: &mut Child,
    binary_name: &str,
    startup_timeout: std::time::Duration,
    fixed_port: Option<u16>,
    probe: Option<&reqwest::Client>,
    endpoint_file: &Path,
    mut stderr_rx: Option<oneshot::Receiver<(u16, String)>>,
) -> Result<(u16, String), SeleniumBaseError> {
    let deadline = Instant::now() + startup_timeout;
    let mut poll_tick = tokio::time::interval(STARTUP_POLL_INTERVAL);
    poll_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Consume the immediate first tick so the first wait sleeps one interval.
    poll_tick.tick().await;
    loop {
        if let Some(rx) = stderr_rx.as_mut() {
            match rx.try_recv() {
                Ok(found) => return Ok(found),
                Err(oneshot::error::TryRecvError::Closed) => stderr_rx = None,
                Err(oneshot::error::TryRecvError::Empty) => {}
            }
        }
        let endpoint = match (fixed_port, probe) {
            (Some(port), Some(probe)) => {
                if let Ok(found) =
                    tokio::time::timeout_at(deadline, advertised_endpoint(probe, port)).await
                {
                    found
                } else {
                    return Err(startup_timeout_error(child, binary_name, startup_timeout));
                }
            }
            _ => match tokio::fs::read_to_string(endpoint_file).await {
                Ok(content) => parse_endpoint(&content),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => {
                    tracing::debug!(
                        path = %endpoint_file.display(),
                        %error,
                        "could not read DevToolsActivePort yet"
                    );
                    None
                }
            },
        };
        if let Some(found) = endpoint {
            return Ok(found);
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(SeleniumBaseError::browser_launch(
                binary_name,
                format!("the browser exited during startup ({status})"),
            ));
        }
        if Instant::now() >= deadline {
            return Err(startup_timeout_error(child, binary_name, startup_timeout));
        }
        if let Some(rx) = stderr_rx.as_mut() {
            tokio::select! {
                biased;
                res = rx => match res {
                    Ok(found) => return Ok(found),
                    Err(_) => stderr_rx = None,
                },
                () = tokio::time::sleep_until(deadline) => {
                    return Err(startup_timeout_error(child, binary_name, startup_timeout));
                }
                _ = poll_tick.tick() => {}
            }
        } else if tokio::time::timeout_at(deadline, poll_tick.tick())
            .await
            .is_err()
        {
            return Err(startup_timeout_error(child, binary_name, startup_timeout));
        }
    }
}

#[cfg(test)]
mod launch_tests {
    use crate::sb_cdp::launch::*;
    use serde_json::{Map, Value, json};

    fn args_for(builder: LaunchOptionsBuilder) -> Vec<String> {
        builder
            .build()
            .expect("build instance")
            .browser_args(Path::new("/tmp/profile"))
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn an_unknown_plugin_name_stops_the_build_and_names_what_is_known() {
        let error = LaunchOptions::builder()
            .plugins_named(["no-such-plugin"])
            .build()
            .expect_err("build should fail");

        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "no-such-plugin"),
            "{error:?}"
        );
        assert!(error.to_string().contains("known:"), "{error}");
    }

    #[cfg(feature = "plugin-shield")]
    #[test]
    fn plugins_named_and_a_selection_become_the_plugins_of_the_options() {
        use crate::base::plugins::PluginSelection;

        let named = LaunchOptions::builder()
            .plugins_named(["shield"])
            .build()
            .expect("build instance");
        assert_eq!(named.plugins.names(), ["shield"]);

        let selection = PluginSelection::new()
            .enable("shield")
            .options("shield", json!({ "level": "strict" }));
        let selected = LaunchOptions::builder()
            .plugin_selection(&selection)
            .build()
            .expect("build instance");
        assert_eq!(selected.plugins.names(), ["shield"]);

        let typo = PluginSelection::new()
            .enable("shield")
            .options("shield", json!({ "lvel": "strict" }));
        let error = LaunchOptions::builder()
            .plugin_selection(&typo)
            .build()
            .expect_err("build should fail");
        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "shield"),
            "{error:?}"
        );

        let twice = LaunchOptions::builder()
            .plugins_named(["shield"])
            .plugin_selection(&PluginSelection::new().enable("shield"))
            .build()
            .expect_err("build should fail");
        assert!(twice.to_string().contains("already in the set"), "{twice}");
    }

    #[cfg(feature = "plugin-shield")]
    #[test]
    fn named_plugins_come_after_the_set_given_to_plugins() {
        use seleniumbase_rs_plugin::{Plugin, PluginSet, async_trait};

        struct Mine;

        #[async_trait]
        impl Plugin for Mine {
            fn name(&self) -> &'static str {
                "mine"
            }
        }

        let options = LaunchOptions::builder()
            .plugins(
                PluginSet::new()
                    .with(Mine)
                    .expect("register plugin in PluginSet"),
            )
            .plugins_named(["shield"])
            .build()
            .expect("build instance");

        assert_eq!(options.plugins.names(), ["mine", "shield"]);
    }

    #[test]
    fn incompatible_modes_are_rejected_at_build_time() {
        assert!(
            LaunchOptions::builder()
                .incognito(true)
                .guest(true)
                .build()
                .is_err()
        );
        assert!(
            LaunchOptions::builder()
                .use_chromium(true)
                .executable_path("/usr/bin/chromium")
                .build()
                .is_err()
        );
    }

    #[test]
    fn the_endpoint_on_a_fixed_port_is_read_from_its_version_document() {
        let version = json!({
            "Browser": "Chrome/155.0.8059.40",
            "webSocketDebuggerUrl": "ws://127.0.0.1:9222/devtools/browser/abc-123"
        });
        assert_eq!(
            parse_version(9222, &version),
            Some((9222, "/devtools/browser/abc-123".to_owned()))
        );
        // Another port's browser, or no address at all, is not this endpoint.
        assert_eq!(parse_version(9333, &version), None);
        assert_eq!(parse_version(9222, &json!({})), None);
        assert_eq!(
            parse_version(
                9222,
                &json!({ "webSocketDebuggerUrl": "http://127.0.0.1:9222/x" })
            ),
            None
        );
    }

    #[tokio::test]
    async fn a_taken_fixed_port_is_refused_before_anything_starts() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = taken.local_addr().expect("address").port();
        // A binary that exists, so only the port can stop the launch.
        let options = LaunchOptions::builder()
            .executable_path(std::env::current_exe().expect("this test binary"))
            .debugging_port(port)
            .build()
            .expect("options");
        let error = launch(&options).await.err().expect("the port is taken");
        assert!(
            error.to_string().contains(&format!("port {port}")),
            "{error}"
        );
    }

    #[test]
    fn chrome_picks_a_free_debugging_port_unless_one_is_given() {
        let picked = args_for(LaunchOptions::builder());
        assert_eq!(picked[0], "--remote-debugging-port=0");
        let fixed = args_for(LaunchOptions::builder().debugging_port(9222));
        assert_eq!(fixed[0], "--remote-debugging-port=9222");
        assert_eq!(
            fixed
                .iter()
                .filter(|arg| arg.starts_with("--remote-debugging-port="))
                .count(),
            1,
            "one port switch: {fixed:?}"
        );
    }

    #[test]
    fn an_unparseable_proxy_is_rejected_at_build_time() {
        assert!(LaunchOptions::builder().proxy("").build().is_err());
        assert!(
            LaunchOptions::builder()
                .proxy("user:pass@")
                .build()
                .is_err()
        );
    }

    #[test]
    fn headless_defaults_to_linux_only_and_can_be_overridden() {
        assert_eq!(
            LaunchOptions::default().is_headless(),
            cfg!(target_os = "linux")
        );
        assert!(
            LaunchOptions::builder()
                .headless(true)
                .build()
                .expect("build instance")
                .is_headless()
        );
        assert!(
            !LaunchOptions::builder()
                .headless(false)
                .build()
                .expect("build instance")
                .is_headless()
        );
    }

    #[test]
    fn each_option_reaches_the_command_line() {
        let args = args_for(
            LaunchOptions::builder()
                .headless(true)
                .incognito(true)
                .no_sandbox(true)
                .lang("de-DE")
                .window_size(1280, 800)
                .arg("--mute-audio"),
        );
        for expected in [
            "--user-data-dir=/tmp/profile",
            "--headless=new",
            "--incognito",
            "--no-sandbox",
            "--lang=de-DE",
            "--window-size=1280,800",
            "--mute-audio",
        ] {
            assert!(args.iter().any(|a| a == expected), "missing {expected}");
        }
        assert!(
            !args.iter().any(|a| a == "--guest"),
            "guest mode was never requested"
        );
        assert_eq!(args.last().map(String::as_str), Some("about:blank"));
    }

    #[test]
    fn a_headed_launch_has_no_headless_flag() {
        let args = args_for(LaunchOptions::builder().headless(false));
        assert!(!args.iter().any(|a| a.starts_with("--headless")));
    }

    #[test]
    fn proxy_credentials_never_reach_the_command_line() {
        let args = args_for(LaunchOptions::builder().proxy("alice:s3cret@proxy.example.com:8080"));
        assert!(
            args.iter()
                .any(|a| a == "--proxy-server=proxy.example.com:8080")
        );
        assert!(
            !args
                .iter()
                .any(|a| a.contains("s3cret") || a.contains("alice"))
        );
    }

    #[test]
    fn credentials_are_split_from_the_server_and_scheme_is_kept() {
        let plain = Proxy::parse("proxy.example.com:8080").expect("parse value");
        assert_eq!(plain.server(), "proxy.example.com:8080");
        assert!(!plain.has_credentials());

        let socks = Proxy::parse("socks5://u:p@10.0.0.1:1080").expect("parse value");
        assert_eq!(socks.server(), "socks5://10.0.0.1:1080");
        assert_eq!(socks.credentials(), Some(("u", "p")));
    }

    #[test]
    fn debug_and_display_never_reveal_credentials() {
        let proxy = Proxy::parse("alice:s3cret@proxy.example.com:8080").expect("parse value");
        let options = LaunchOptions::builder()
            .proxy("alice:s3cret@proxy.example.com:8080")
            .build()
            .expect("build instance");
        for rendered in [
            format!("{proxy:?}"),
            format!("{proxy}"),
            format!("{options:?}"),
        ] {
            assert!(
                !rendered.contains("s3cret"),
                "leaked the password: {rendered}"
            );
            assert!(
                !rendered.contains("alice"),
                "leaked the username: {rendered}"
            );
        }
    }

    #[test]
    fn endpoint_files_are_read_and_malformed_ones_rejected() {
        assert_eq!(
            parse_endpoint("43211\n/devtools/browser/abc-123\n"),
            Some((43211, "/devtools/browser/abc-123".to_owned()))
        );
        for bad in [
            "",
            "not-a-port\n/devtools/browser/x",
            "9222\n",
            "9222\nno-slash",
        ] {
            assert_eq!(parse_endpoint(bad), None, "accepted {bad:?}");
        }
    }

    #[test]
    fn an_extension_turns_on_loading_it_over_the_protocol() {
        let plain = args_for(LaunchOptions::builder());
        assert!(
            !plain
                .iter()
                .any(|a| a == "--enable-unsafe-extension-debugging")
        );

        let with = args_for(LaunchOptions::builder().extension("/opt/extensions/helper"));
        assert!(
            with.iter()
                .any(|a| a == "--enable-unsafe-extension-debugging")
        );
        assert!(
            !with.iter().any(|a| a.starts_with("--load-extension")),
            "branded Chrome ignores the switch, so the protocol loads it"
        );
    }

    fn read_preferences(profile: &Path) -> Value {
        let text = std::fs::read_to_string(profile.join("Default").join("Preferences"))
            .expect("read file to string");
        serde_json::from_str(&text).expect("parse JSON string")
    }

    #[test]
    fn preferences_are_merged_into_the_profiles_own() {
        let profile = tempfile::tempdir().expect("create temp directory");
        let default = profile.path().join("Default");
        std::fs::create_dir_all(&default).expect("create directory");
        std::fs::write(
            default.join("Preferences"),
            r#"{"profile":{"name":"Work","exit_type":"Normal"},"keep":1}"#,
        )
        .expect("write test file");
        let options = LaunchOptions::builder()
            .preference("profile.exit_type", "Crashed")
            .preference("webkit", json!({ "webprefs": { "default_font_size": 22 } }))
            .preference(
                "profile",
                json!({ "content_settings": { "exceptions": { "https://a.test:443,*": 1 } } }),
            )
            .build()
            .expect("build instance");

        write_preferences(profile.path(), &options.prefs)
            .expect("write preferences should succeed");

        let written = read_preferences(profile.path());
        assert_eq!(written["keep"], 1, "what was there stays");
        assert_eq!(written["profile"]["name"], "Work");
        assert_eq!(
            written["profile"]["exit_type"], "Crashed",
            "a dotted name is a path"
        );
        assert_eq!(written["webkit"]["webprefs"]["default_font_size"], 22);
        assert_eq!(
            written["profile"]["content_settings"]["exceptions"]["https://a.test:443,*"], 1,
            "dots inside a nested key are part of the key"
        );
    }

    #[test]
    fn a_fresh_profile_gets_preferences_and_a_damaged_file_is_left_alone() {
        let mut prefs = Map::new();
        prefs.insert("intl.accept_languages".to_owned(), json!("de-DE"));

        let fresh = tempfile::tempdir().expect("create temp directory");
        write_preferences(fresh.path(), &prefs).expect("write preferences should succeed");
        assert_eq!(
            read_preferences(fresh.path()),
            json!({ "intl": { "accept_languages": "de-DE" } })
        );

        let damaged = tempfile::tempdir().expect("create temp directory");
        let file = damaged.path().join("Default").join("Preferences");
        std::fs::create_dir_all(damaged.path().join("Default")).expect("create directory");
        std::fs::write(&file, "not json").expect("write test file");
        let error =
            write_preferences(damaged.path(), &prefs).expect_err("write preferences should fail");
        assert!(
            matches!(error.kind(), ErrorKind::InvalidConfig(_)),
            "{error:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&file).expect("read file to string"),
            "not json"
        );
    }

    fn password_prompts_are_off(written: &Value) -> bool {
        written["profile"]["password_manager_leak_detection"] == false
            && written["profile"]["password_manager_enabled"] == false
            && written["credentials_enable_service"] == false
    }

    #[test]
    fn a_throwaway_profile_starts_with_the_password_prompts_off() {
        let profile = tempfile::tempdir().expect("create throwaway profile tempdir");
        write_profile_preferences(profile.path(), ProfileOwnership::ManagedTemp, &Map::new())
            .expect("write managed profile preferences");
        let written = read_preferences(profile.path());
        assert!(password_prompts_are_off(&written), "{written}");
    }

    #[test]
    fn the_callers_preferences_win_over_the_defaults_and_sit_beside_them() {
        let profile = tempfile::tempdir().expect("create profile tempdir");
        let options = LaunchOptions::builder()
            .preference("profile.password_manager_leak_detection", true)
            .preference("intl.accept_languages", "de-DE")
            .build()
            .expect("build launch options with preferences");
        write_profile_preferences(
            profile.path(),
            ProfileOwnership::ManagedTemp,
            &options.prefs,
        )
        .expect("write merged profile preferences");
        let written = read_preferences(profile.path());
        assert_eq!(written["profile"]["password_manager_leak_detection"], true);
        assert_eq!(written["profile"]["password_manager_enabled"], false);
        assert_eq!(written["credentials_enable_service"], false);
        assert_eq!(written["intl"]["accept_languages"], "de-DE");
    }

    #[test]
    fn a_profile_the_caller_named_is_left_as_it_is() {
        let profile = tempfile::tempdir().expect("create caller-owned profile tempdir");
        write_profile_preferences(profile.path(), ProfileOwnership::CallerOwned, &Map::new())
            .expect("skip empty caller-owned preferences");
        assert!(
            !profile.path().join("Default").join("Preferences").exists(),
            "nothing is written into a profile the caller owns"
        );

        let mut prefs = Map::new();
        prefs.insert("intl.accept_languages".to_owned(), json!("de-DE"));
        write_profile_preferences(profile.path(), ProfileOwnership::CallerOwned, &prefs)
            .expect("write caller-owned preferences");
        let written = read_preferences(profile.path());
        assert_eq!(written, json!({ "intl": { "accept_languages": "de-DE" } }));
    }

    #[test]
    fn parse_devtools_stderr_line_extracts_port_and_path() {
        assert_eq!(
            parse_devtools_stderr_line(
                "\nDevTools listening on ws://127.0.0.1:41234/devtools/browser/abc-123\n"
            ),
            Some((41234, "/devtools/browser/abc-123".to_owned()))
        );
        assert_eq!(
            parse_devtools_stderr_line(
                "[1234:5678] DevTools listening on ws://[::1]:9222/devtools/browser/xyz"
            ),
            Some((9222, "/devtools/browser/xyz".to_owned()))
        );
        assert_eq!(parse_devtools_stderr_line("unrelated chromium log"), None);
    }

    #[test]
    fn a_missing_explicit_executable_is_a_launch_error() {
        let options = LaunchOptions::builder()
            .executable_path("/definitely/not/a/browser")
            .build()
            .expect("build instance");
        assert!(matches!(
            options
                .resolve_binary()
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::BrowserLaunch { .. })
        ));
    }
}
