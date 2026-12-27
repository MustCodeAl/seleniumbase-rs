//! Describing and starting a Chrome process with a DevTools endpoint.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Instant;

use serde_json::{Map, Value};
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::{Child, ChildStderr, Command};
use tokio::sync::oneshot;

use crate::base::binaries::Platform;
use crate::base::virtual_display::{self, BrowserWindow, XvfbProcess};
use crate::common::orphan_guard::OrphanGuard;
use crate::error::{ErrorKind, SeleniumBaseError};

mod bridge;
mod layers;
pub(super) mod options;
mod switches;
pub(super) mod types;

pub use options::{LaunchOptions, LaunchOptionsBuilder};
#[cfg(test)]
mod tests;
pub(crate) use types::DEFAULT_STARTUP_TIMEOUT;
pub use types::{Proxy, WorkerOverrides};
use types::{STARTUP_POLL_INTERVAL, VERSION_PROBE_TIMEOUT};

/// A running browser and the DevTools endpoint it published.
pub(crate) struct LaunchedBrowser {
    pub(crate) binary: PathBuf,
    pub(crate) child: Child,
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
    let fresh_profile = profile.is_some();
    if fresh_profile && options.prefs.is_empty() {
        let dir = profile_dir.join("Default");
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::write(dir.join("Preferences"), default_profile_preferences_bytes()).await?;
        return Ok((profile_dir, profile));
    }
    let prefs_dir = profile_dir.clone();
    let prefs = options.prefs.clone();
    let prefs_binary = binary_name.to_owned();
    tokio::task::spawn_blocking(move || {
        write_profile_preferences(&prefs_dir, fresh_profile, &prefs)
    })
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

fn default_profile_preferences_bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES
        .get_or_init(|| {
            let defaults = crate::base::password_prompts::preferences();
            let mut merged = Map::new();
            for (name, value) in &defaults {
                let path: Vec<&str> = name.split('.').collect();
                merge_at(&mut merged, &path, value);
            }
            serde_json::to_vec(&Value::Object(merged)).unwrap_or_else(|_| b"{}".to_vec())
        })
        .as_slice()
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

/// Strips a CRX2 or CRX3 header (`Cr24` magic) to expose the embedded ZIP payload.
fn crx_zip_payload(bytes: &[u8]) -> Result<&[u8], SeleniumBaseError> {
    if !bytes.starts_with(b"Cr24") {
        return Ok(bytes);
    }
    let version_bytes: [u8; 4] = bytes
        .get(4..8)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| SeleniumBaseError::invalid_config("truncated CRX header"))?;
    let offset = match u32::from_le_bytes(version_bytes) {
        2 => {
            let pk_bytes: [u8; 4] = bytes
                .get(8..12)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| SeleniumBaseError::invalid_config("truncated CRX2 header"))?;
            let sig_bytes: [u8; 4] = bytes
                .get(12..16)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| SeleniumBaseError::invalid_config("truncated CRX2 header"))?;
            let pk_len = usize::try_from(u32::from_le_bytes(pk_bytes)).map_err(|error| {
                SeleniumBaseError::invalid_config(format!(
                    "CRX2 public key length overflow: {error:#}"
                ))
                .with_source(error)
            })?;
            let sig_len = usize::try_from(u32::from_le_bytes(sig_bytes)).map_err(|error| {
                SeleniumBaseError::invalid_config(format!(
                    "CRX2 signature length overflow: {error:#}"
                ))
                .with_source(error)
            })?;
            16usize
                .checked_add(pk_len)
                .and_then(|n| n.checked_add(sig_len))
                .ok_or_else(|| SeleniumBaseError::invalid_config("CRX2 header length overflow"))?
        }
        3 => {
            let hdr_bytes: [u8; 4] = bytes
                .get(8..12)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| SeleniumBaseError::invalid_config("truncated CRX3 header"))?;
            let hdr_len = usize::try_from(u32::from_le_bytes(hdr_bytes)).map_err(|error| {
                SeleniumBaseError::invalid_config(format!("CRX3 header length overflow: {error:#}"))
                    .with_source(error)
            })?;
            12usize
                .checked_add(hdr_len)
                .ok_or_else(|| SeleniumBaseError::invalid_config("CRX3 header length overflow"))?
        }
        version => {
            return Err(SeleniumBaseError::invalid_config(format!(
                "unsupported CRX format version {version}"
            )));
        }
    };
    bytes
        .get(offset..)
        .ok_or_else(|| SeleniumBaseError::invalid_config("CRX header extends past end of file"))
}

fn sanitize_ext_stem(path: &Path) -> String {
    let raw = path.file_stem().and_then(|s| s.to_str()).unwrap_or("ext");
    let clean: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "ext".to_owned()
    } else {
        clean
    }
}

/// Unpacks `.zip`/`.crx` extension archives into `profile_dir/sb-extensions/` if
/// `manifest.json` is not already present there.
fn unpack_extension_archives(
    archives: &[crate::base::options::ExtensionArchive],
    profile_dir: &Path,
) -> Result<Vec<PathBuf>, SeleniumBaseError> {
    if archives.is_empty() {
        return Ok(Vec::new());
    }
    let root = profile_dir.join("sb-extensions");
    let mut dirs = Vec::with_capacity(archives.len());
    for (index, archive) in archives.iter().enumerate() {
        let dest = root.join(format!("{index}-{}", sanitize_ext_stem(archive.path())));
        if !dest.join("manifest.json").is_file() {
            let bytes = std::fs::read(archive.path()).map_err(|error| {
                SeleniumBaseError::invalid_config(format!(
                    "cannot read extension archive {}: {error:#}",
                    archive.path().display()
                ))
                .with_source(error)
            })?;
            let payload = crx_zip_payload(&bytes)?;
            crate::base::extensions::extract_extension(payload, &dest)?;
        }
        dirs.push(dest);
    }
    Ok(dirs)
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
    let unpacked_extensions = if options.extension_archives.is_empty() {
        Vec::new()
    } else {
        let archives = options.extension_archives.clone();
        let target_profile = profile_dir.clone();
        let ext_binary = binary_name.clone();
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
            })??
    };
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
    let mut command = Command::new(&binary);
    command
        .args(options.browser_args(&profile_dir))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(display) = &display {
        command.env("DISPLAY", display.display());
    }

    guard.enroll_tokio(&mut command);
    let mut child = command.spawn().map_err(|e| {
        SeleniumBaseError::new(
            ErrorKind::BrowserLaunch {
                binary: binary_name.clone(),
                reason: format!("failed to spawn browser process: {e:#}"),
            },
            e,
        )
    })?;
    let stderr_rx = child
        .stderr
        .take()
        .map(|stderr| watch_stderr_endpoint(stderr, fixed_port));

    let (port, path) = wait_for_devtools_endpoint(
        &mut child,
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
        child,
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
            (Some(port), Some(probe)) => advertised_endpoint(probe, port).await,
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
            let _ = child.start_kill();
            return Err(SeleniumBaseError::browser_launch(
                binary_name,
                format!("no DevTools endpoint appeared within {startup_timeout:?}"),
            ));
        }
        if let Some(rx) = stderr_rx.as_mut() {
            tokio::select! {
                biased;
                res = rx => {
                    match res {
                        Ok(found) => return Ok(found),
                        Err(_) => stderr_rx = None,
                    }
                }
                _ = poll_tick.tick() => {}
            }
        } else {
            poll_tick.tick().await;
        }
    }
}

/// Merges `prefs` into the profile's `Default/Preferences`, which Chrome reads
/// when it starts.
///
/// A dotted top-level name is a path into the file; objects are merged key by
/// key, so what the profile already holds stays unless a preference replaces
/// it. A file that is not a JSON object is left alone and reported.
#[cfg(test)]
pub(crate) fn write_preferences(
    profile_dir: &Path,
    prefs: &Map<String, Value>,
) -> Result<(), SeleniumBaseError> {
    write_preference_layers(profile_dir, &[prefs])
}

fn write_preference_layers(
    profile_dir: &Path,
    layers: &[&Map<String, Value>],
) -> Result<(), SeleniumBaseError> {
    let dir = profile_dir.join("Default");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("Preferences");
    let mut current = match std::fs::read_to_string(&file) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(map)) => map,
            _ => {
                return Err(SeleniumBaseError::invalid_config(format!(
                    "{} is not a JSON object, so the preferences were not written into it",
                    file.display()
                )));
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(error) => return Err(error.into()),
    };
    for prefs in layers {
        for (name, value) in *prefs {
            let path: Vec<&str> = name.split('.').collect();
            merge_at(&mut current, &path, value);
        }
    }
    std::fs::write(&file, serde_json::to_vec(&Value::Object(current))?)?;
    Ok(())
}

/// Writes the preferences a browser starts with into `profile_dir`.
///
/// `own_profile` says the profile is a throwaway one this launch made. Such a
/// profile first gets the library's defaults, which keep Chrome's password
/// prompts from taking the keyboard from the page (see
/// [`password_prompts`](crate::base::password_prompts)); then `prefs`, the
/// ones the caller set, which win. A profile the caller named is the caller's:
/// only `prefs` go into it, and nothing is written when there are none.
pub(crate) fn write_profile_preferences(
    profile_dir: &Path,
    own_profile: bool,
    prefs: &Map<String, Value>,
) -> Result<(), SeleniumBaseError> {
    if own_profile {
        let defaults = crate::base::password_prompts::preferences();
        if prefs.is_empty() {
            write_preference_layers(profile_dir, &[&defaults])?;
        } else {
            write_preference_layers(profile_dir, &[&defaults, prefs])?;
        }
    } else if !prefs.is_empty() {
        write_preference_layers(profile_dir, &[prefs])?;
    }

    Ok(())
}

/// Sets the preference at `path` in `target` to `value`, making the objects on
/// the way where they are missing.
fn merge_at(target: &mut Map<String, Value>, path: &[&str], value: &Value) {
    match path {
        [] => {}
        [last] => merge_value(target, last, value),
        [first, rest @ ..] => {
            let entry = target
                .entry((*first).to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if !entry.is_object() {
                *entry = Value::Object(Map::new());
            }
            if let Value::Object(next) = entry {
                merge_at(next, rest, value);
            }
        }
    }
}

/// Sets `key` in `target` to `value`, merging two objects key by key.
fn merge_value(target: &mut Map<String, Value>, key: &str, value: &Value) {
    match (target.get_mut(key), value) {
        (Some(Value::Object(existing)), Value::Object(incoming)) => {
            for (inner, inner_value) in incoming {
                merge_value(existing, inner, inner_value);
            }
        }
        _ => {
            target.insert(key.to_owned(), value.clone());
        }
    }
}

/// The browser endpoint Chrome advertises on a fixed `port`: the port and the
/// WebSocket path of its `/json/version`, once it answers there.
async fn advertised_endpoint(probe: &reqwest::Client, port: u16) -> Option<(u16, String)> {
    let response = match probe
        .get(format!("http://127.0.0.1:{port}/json/version"))
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => {
            tracing::trace!(port, %error, "DevTools /json/version probe failed");
            return None;
        }
    };
    let version: Value = match response.json().await {
        Ok(version) => version,
        Err(error) => {
            tracing::trace!(port, %error, "DevTools /json/version response was not valid JSON");
            return None;
        }
    };
    parse_version(port, &version)
}

/// The path of the `webSocketDebuggerUrl` in a `/json/version` document, when
/// that address is on `port`.
fn parse_version(port: u16, version: &Value) -> Option<(u16, String)> {
    let url = version["webSocketDebuggerUrl"].as_str()?;
    let (authority, path) = url.strip_prefix("ws://")?.split_once('/')?;
    let advertised: u16 = authority.rsplit_once(':')?.1.parse().ok()?;
    (advertised == port).then(|| (port, format!("/{path}")))
}

/// Parses Chrome's `DevTools listening on ws://127.0.0.1:<port><path>` stderr line.
fn parse_devtools_stderr_line(line: &str) -> Option<(u16, String)> {
    const PREFIX: &str = "DevTools listening on ws://";
    let start = line.find(PREFIX)? + PREFIX.len();
    let rest = line[start..].trim();
    let (authority, path_rest) = rest.split_once('/')?;
    let port: u16 = authority.rsplit_once(':')?.1.parse().ok()?;
    let path = path_rest.split_whitespace().next()?;
    (!path.is_empty()).then(|| (port, format!("/{path}")))
}

/// Parses `DevToolsActivePort`: the port on the first line, the browser
/// WebSocket path on the second.
fn parse_endpoint(content: &str) -> Option<(u16, String)> {
    let mut lines = content.lines();
    let port = lines.next()?.trim().parse().ok()?;
    let path = lines.next()?.trim();
    path.starts_with('/').then(|| (port, path.to_owned()))
}

#[cfg(test)]
mod launch_tests {
    use crate::sb_cdp::launch::*;
    use serde_json::json;

    fn args_for(builder: LaunchOptionsBuilder) -> Vec<String> {
        builder
            .build()
            .unwrap()
            .browser_args(Path::new("/tmp/profile"))
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn an_unknown_plugin_name_stops_the_build_and_names_what_is_known() {
        let error = LaunchOptions::builder()
            .plugins_named(["no-such-plugin"])
            .build()
            .unwrap_err();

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
            .unwrap();
        assert_eq!(named.plugins.names(), ["shield"]);

        let selection = PluginSelection::new()
            .enable("shield")
            .options("shield", json!({ "level": "strict" }));
        let selected = LaunchOptions::builder()
            .plugin_selection(&selection)
            .build()
            .unwrap();
        assert_eq!(selected.plugins.names(), ["shield"]);

        let typo = PluginSelection::new()
            .enable("shield")
            .options("shield", json!({ "lvel": "strict" }));
        let error = LaunchOptions::builder()
            .plugin_selection(&typo)
            .build()
            .unwrap_err();
        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "shield"),
            "{error:?}"
        );

        let twice = LaunchOptions::builder()
            .plugins_named(["shield"])
            .plugin_selection(&PluginSelection::new().enable("shield"))
            .build()
            .unwrap_err();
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
            .plugins(PluginSet::new().with(Mine).unwrap())
            .plugins_named(["shield"])
            .build()
            .unwrap();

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
                .unwrap()
                .is_headless()
        );
        assert!(
            !LaunchOptions::builder()
                .headless(false)
                .build()
                .unwrap()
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
        let plain = Proxy::parse("proxy.example.com:8080").unwrap();
        assert_eq!(plain.server(), "proxy.example.com:8080");
        assert!(!plain.has_credentials());

        let socks = Proxy::parse("socks5://u:p@10.0.0.1:1080").unwrap();
        assert_eq!(socks.server(), "socks5://10.0.0.1:1080");
        assert_eq!(socks.credentials(), Some(("u", "p")));
    }

    #[test]
    fn debug_and_display_never_reveal_credentials() {
        let proxy = Proxy::parse("alice:s3cret@proxy.example.com:8080").unwrap();
        let options = LaunchOptions::builder()
            .proxy("alice:s3cret@proxy.example.com:8080")
            .build()
            .unwrap();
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
        let text = std::fs::read_to_string(profile.join("Default").join("Preferences")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn preferences_are_merged_into_the_profiles_own() {
        let profile = tempfile::tempdir().unwrap();
        let default = profile.path().join("Default");
        std::fs::create_dir_all(&default).unwrap();
        std::fs::write(
            default.join("Preferences"),
            r#"{"profile":{"name":"Work","exit_type":"Normal"},"keep":1}"#,
        )
        .unwrap();
        let options = LaunchOptions::builder()
            .preference("profile.exit_type", "Crashed")
            .preference("webkit", json!({ "webprefs": { "default_font_size": 22 } }))
            .preference(
                "profile",
                json!({ "content_settings": { "exceptions": { "https://a.test:443,*": 1 } } }),
            )
            .build()
            .unwrap();

        write_preferences(profile.path(), &options.prefs).unwrap();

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

        let fresh = tempfile::tempdir().unwrap();
        write_preferences(fresh.path(), &prefs).unwrap();
        assert_eq!(
            read_preferences(fresh.path()),
            json!({ "intl": { "accept_languages": "de-DE" } })
        );

        let damaged = tempfile::tempdir().unwrap();
        let file = damaged.path().join("Default").join("Preferences");
        std::fs::create_dir_all(damaged.path().join("Default")).unwrap();
        std::fs::write(&file, "not json").unwrap();
        let error = write_preferences(damaged.path(), &prefs).unwrap_err();
        assert!(
            matches!(error.kind(), ErrorKind::InvalidConfig(_)),
            "{error:?}"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
    }

    fn password_prompts_are_off(written: &Value) -> bool {
        written["profile"]["password_manager_leak_detection"] == false
            && written["profile"]["password_manager_enabled"] == false
            && written["credentials_enable_service"] == false
    }

    #[test]
    fn a_throwaway_profile_starts_with_the_password_prompts_off() {
        let profile = tempfile::tempdir().unwrap();
        write_profile_preferences(profile.path(), true, &Map::new()).unwrap();
        let written = read_preferences(profile.path());
        assert!(password_prompts_are_off(&written), "{written}");
    }

    #[test]
    fn the_callers_preferences_win_over_the_defaults_and_sit_beside_them() {
        let profile = tempfile::tempdir().unwrap();
        let options = LaunchOptions::builder()
            .preference("profile.password_manager_leak_detection", true)
            .preference("intl.accept_languages", "de-DE")
            .build()
            .unwrap();
        write_profile_preferences(profile.path(), true, &options.prefs).unwrap();
        let written = read_preferences(profile.path());
        assert_eq!(written["profile"]["password_manager_leak_detection"], true);
        assert_eq!(written["profile"]["password_manager_enabled"], false);
        assert_eq!(written["credentials_enable_service"], false);
        assert_eq!(written["intl"]["accept_languages"], "de-DE");
    }

    #[test]
    fn a_profile_the_caller_named_is_left_as_it_is() {
        let profile = tempfile::tempdir().unwrap();
        write_profile_preferences(profile.path(), false, &Map::new()).unwrap();
        assert!(
            !profile.path().join("Default").join("Preferences").exists(),
            "nothing is written into a profile the caller owns"
        );

        let mut prefs = Map::new();
        prefs.insert("intl.accept_languages".to_owned(), json!("de-DE"));
        write_profile_preferences(profile.path(), false, &prefs).unwrap();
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
            .unwrap();
        assert!(matches!(
            options
                .resolve_binary()
                .map_err(SeleniumBaseError::into_kind),
            Err(ErrorKind::BrowserLaunch { .. })
        ));
    }
}
