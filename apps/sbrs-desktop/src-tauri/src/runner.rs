//! Async test and CLI subprocess runner with live output streaming and cancellation.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Runtime};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

use crate::discovery::{DiscoveryError, TargetKind};
use crate::error::DesktopError;

/// Options submitted by the UI for launching a Cargo or `sbrs` run.
#[derive(Debug, Clone, Deserialize)]
pub struct RunRequest {
    /// Workspace root directory.
    pub workspace: String,
    /// Kind of execution (`cargo_target` or `sbrs_cli`).
    pub mode: RunMode,
    /// Target name (`tests/<name>` or `examples/<name>`) for `cargo_target`.
    pub target: Option<String>,
    /// Target classification (`unit_suite`, `integration_test`, `example`).
    pub target_kind: Option<TargetKind>,
    /// Optional `-k` / test filter expression.
    pub filter: Option<String>,
    /// Optional Cargo features list (comma-separated).
    pub features: Option<String>,
    /// Include `#[ignore]`d tests (real-browser runs).
    pub include_ignored: bool,
    /// Browser name (`chrome`, `chromium`, `edge`, `firefox`, `safari`, `brave`, `opera`, `vivaldi`, `comet`, `cft`, `chs`).
    pub browser: Option<String>,
    /// Driver mode (`webdriver`, `cdp`, `uc`; maps to `SB_MODE`).
    #[serde(default)]
    pub driver_mode: Option<String>,
    /// Proxy server specification (`SB_PROXY`).
    #[serde(default)]
    pub proxy: Option<String>,
    /// Run headless (`SB_HEADLESS=true`).
    pub headless: bool,
    /// Demo mode (`SB_DEMO=true`).
    pub demo: bool,
    /// Slow mode (`SB_SLOW=true`).
    pub slow: bool,
    /// Stealth UC mode (`SB_UC=true`).
    pub uc: bool,
    /// Reuse browser session (`SB_REUSE_SESSION=true`).
    pub reuse_session: bool,
    /// Incognito browser window (`SB_INCOGNITO=true`).
    pub incognito: bool,
    /// Ad-block mode (`SB_AD_BLOCK=true`).
    pub ad_block: bool,
    /// Shift+Esc recorder end hook (`SB_ESC_END=true`).
    #[serde(default)]
    pub esc_end: bool,
    /// Write live dashboard HTML report (`SB_DASHBOARD=true`).
    #[serde(default)]
    pub dashboard: bool,
    /// HTML report output path (`SB_HTML`).
    #[serde(default)]
    pub html_report: Option<String>,
    /// Allure results output directory (`SB_ALLURE_DIR`).
    #[serde(default)]
    pub allure_dir: Option<String>,
    /// Custom arguments passed directly to `sbrs` when `mode == sbrs_cli`.
    pub cli_args: Option<Vec<String>>,
    /// Extra environment variables (`KEY=VALUE` pairs or map).
    pub extra_env: Option<BTreeMap<String, String>>,
}

/// How a command is launched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunMode {
    /// Invoke `cargo test` or `cargo run --example`.
    CargoTarget,
    /// Invoke `sbrs <args...>`.
    SbrsCli,
}

/// Line streamed to the frontend while a command executes.
#[derive(Debug, Clone, Serialize)]
pub struct RunnerLogEvent {
    /// Run identifier.
    pub run_id: u64,
    /// `"stdout"` or `"stderr"` or `"meta"`.
    pub stream: String,
    /// Single log line.
    pub line: String,
}

/// Completion event emitted when the subprocess finishes or is stopped.
#[derive(Debug, Clone, Serialize)]
pub struct RunnerFinishedEvent {
    /// Run identifier.
    pub run_id: u64,
    /// OS exit code if available.
    pub exit_code: Option<i32>,
    /// Whether the process exited cleanly with status 0.
    pub success: bool,
    /// Whether the run was stopped by the user.
    pub stopped: bool,
    /// Total elapsed wall time in milliseconds.
    pub duration_ms: u64,
}

/// Tracks the currently running child process so `Stop` terminates it reliably.
#[derive(Default)]
pub struct RunnerState {
    active: Mutex<Option<ActiveRun>>,
    next_id: Mutex<u64>,
}

struct ActiveRun {
    run_id: u64,
    child: Child,
    stopped: Arc<std::sync::atomic::AtomicBool>,
}

impl RunnerState {
    /// Stops any active child process. Returns `true` if a process was killed.
    pub async fn stop(&self) -> Result<bool, DesktopError> {
        let mut guard = self.active.lock().await;
        if let Some(mut run) = guard.take() {
            run.stopped.store(true, std::sync::atomic::Ordering::SeqCst);
            run.child.kill().await.map_err(DesktopError::Kill)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Starts a new test/CLI run and streams logs back to the Tauri window.
    pub async fn start<R: Runtime>(
        state: Arc<Self>,
        app: AppHandle<R>,
        req: RunRequest,
        sbrs_bin: Option<String>,
    ) -> Result<u64, DesktopError> {
        {
            let guard = state.active.lock().await;
            if guard.is_some() {
                return Err(DesktopError::InvalidRequest(
                    "a run is already in progress; stop it before starting another".to_owned(),
                ));
            }
        }

        let workspace = PathBuf::from(&req.workspace);
        match tokio::fs::metadata(&workspace).await {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(DiscoveryError::WorkspaceNotFound(workspace).into()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(DiscoveryError::WorkspaceNotFound(workspace).into());
            }
            Err(err) => return Err(DesktopError::io("inspect", &workspace, err)),
        }

        let run_id = {
            let mut id_guard = state.next_id.lock().await;
            *id_guard += 1;
            *id_guard
        };

        let (program, args) = build_command(&req, sbrs_bin)?;
        let mut cmd = Command::new(&program);
        cmd.current_dir(&workspace)
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        apply_env(&mut cmd, &req);

        let _ = app.emit(
            "runner-log",
            RunnerLogEvent {
                run_id,
                stream: "meta".to_owned(),
                line: format!("$ {} {}", program, args.join(" ")),
            },
        );

        let mut child = cmd.spawn().map_err(|source| DesktopError::Spawn {
            program: program.clone(),
            source,
        })?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stopped_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));

        {
            let mut guard = state.active.lock().await;
            *guard = Some(ActiveRun {
                run_id,
                child,
                stopped: stopped_flag.clone(),
            });
        }

        let out_task =
            tauri::async_runtime::spawn(forward_log_stream(app.clone(), run_id, "stdout", stdout));
        let err_task =
            tauri::async_runtime::spawn(forward_log_stream(app.clone(), run_id, "stderr", stderr));

        let state_bg = state.clone();
        tauri::async_runtime::spawn(async move {
            let started = Instant::now();
            let status = loop {
                let poll = {
                    let mut guard = state_bg.active.lock().await;
                    match guard.as_mut() {
                        Some(active) if active.run_id == run_id => match active.child.try_wait() {
                            Ok(Some(status)) => {
                                let _ = guard.take();
                                Some(Ok(status))
                            }
                            Ok(None) => None,
                            Err(err) => {
                                let _ = guard.take();
                                Some(Err(err))
                            }
                        },
                        _ => break None,
                    }
                };
                if let Some(res) = poll {
                    break res.ok();
                }
                tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            };

            if let Err(error) = out_task.await {
                eprintln!("sbrs-desktop stdout reader failed: {error}");
            }
            if let Err(error) = err_task.await {
                eprintln!("sbrs-desktop stderr reader failed: {error}");
            }

            let stopped = stopped_flag.load(std::sync::atomic::Ordering::SeqCst);
            let exit_code = status.and_then(|s| s.code());
            let success = status.is_some_and(|s| s.success()) && !stopped;
            let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

            let _ = app.emit(
                "runner-finished",
                RunnerFinishedEvent {
                    run_id,
                    exit_code,
                    success,
                    stopped,
                    duration_ms,
                },
            );
        });

        Ok(run_id)
    }
}

async fn forward_log_stream<R, T>(
    app: AppHandle<R>,
    run_id: u64,
    stream: &'static str,
    pipe: Option<T>,
) where
    R: Runtime,
    T: tokio::io::AsyncRead + Unpin + Send,
{
    let Some(pipe) = pipe else {
        return;
    };
    let mut lines = BufReader::new(pipe).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let _ = app.emit(
            "runner-log",
            RunnerLogEvent {
                run_id,
                stream: stream.to_owned(),
                line,
            },
        );
    }
}

fn append_features(args: &mut Vec<String>, req: &RunRequest) {
    if let Some(feat) = req
        .features
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--features".to_owned());
        args.push(feat.to_owned());
    }
}

fn append_test_args(args: &mut Vec<String>, req: &RunRequest) {
    append_features(args, req);
    if let Some(filter) = req
        .filter
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push(filter.to_owned());
    }
    if req.include_ignored {
        args.push("--".to_owned());
        args.push("--ignored".to_owned());
        args.push("--nocapture".to_owned());
    }
}

fn build_command(
    req: &RunRequest,
    sbrs_bin: Option<String>,
) -> Result<(String, Vec<String>), DesktopError> {
    match req.mode {
        RunMode::CargoTarget => {
            let mut args = Vec::new();
            let kind = req.target_kind.unwrap_or(TargetKind::IntegrationTest);
            match kind {
                TargetKind::Example => {
                    let name =
                        req.target
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                DesktopError::InvalidRequest(
                                    "missing example target name".to_owned(),
                                )
                            })?;
                    args.extend(["run".to_owned(), "--example".to_owned(), name.to_owned()]);
                    append_features(&mut args, req);
                    if let Some(cli_args) = req.cli_args.as_deref().filter(|v| !v.is_empty()) {
                        args.push("--".to_owned());
                        args.extend(cli_args.iter().cloned());
                    }
                }
                TargetKind::UnitSuite => {
                    args.extend(["test".to_owned(), "--lib".to_owned()]);
                    append_test_args(&mut args, req);
                }
                TargetKind::IntegrationTest => {
                    let name =
                        req.target
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                DesktopError::InvalidRequest("missing test target name".to_owned())
                            })?;
                    args.extend(["test".to_owned(), "--test".to_owned(), name.to_owned()]);
                    append_test_args(&mut args, req);
                }
            }
            Ok(("cargo".to_owned(), args))
        }
        RunMode::SbrsCli => {
            let cli_args = req
                .cli_args
                .clone()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| {
                    DesktopError::InvalidRequest("missing CLI arguments for sbrs".to_owned())
                })?;
            if let Some(bin) = sbrs_bin {
                Ok((bin, cli_args))
            } else {
                let mut args = vec![
                    "run".to_owned(),
                    "--bin".to_owned(),
                    "sbrs".to_owned(),
                    "--".to_owned(),
                ];
                args.extend(cli_args);
                Ok(("cargo".to_owned(), args))
            }
        }
    }
}

fn collect_env(req: &RunRequest) -> Vec<(String, String)> {
    let mut vars = Vec::new();
    for (opt, key) in [
        (req.browser.as_deref(), "SB_BROWSER"),
        (req.driver_mode.as_deref(), "SB_MODE"),
        (req.proxy.as_deref(), "SB_PROXY"),
        (req.html_report.as_deref(), "SB_HTML"),
        (req.allure_dir.as_deref(), "SB_ALLURE_DIR"),
    ] {
        if let Some(val) = opt.map(str::trim).filter(|s| !s.is_empty()) {
            vars.push((key.to_owned(), val.to_owned()));
        }
    }
    for (enabled, key) in [
        (req.headless, "SB_HEADLESS"),
        (req.demo, "SB_DEMO"),
        (req.slow, "SB_SLOW"),
        (req.uc, "SB_UC"),
        (req.reuse_session, "SB_REUSE_SESSION"),
        (req.incognito, "SB_INCOGNITO"),
        (req.ad_block, "SB_AD_BLOCK"),
        (req.esc_end, "SB_ESC_END"),
        (req.dashboard, "SB_DASHBOARD"),
    ] {
        if enabled {
            vars.push((key.to_owned(), "true".to_owned()));
        }
    }
    if let Some(extra) = &req.extra_env {
        for (k, v) in extra {
            if !k.trim().is_empty() {
                vars.push((k.trim().to_owned(), v.clone()));
            }
        }
    }
    vars
}

fn apply_env(cmd: &mut Command, req: &RunRequest) {
    for (k, v) in collect_env(req) {
        cmd.env(k, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_request(kind: TargetKind) -> RunRequest {
        RunRequest {
            workspace: ".".to_owned(),
            mode: RunMode::CargoTarget,
            target: Some("smoke".to_owned()),
            target_kind: Some(kind),
            filter: None,
            features: None,
            include_ignored: false,
            browser: None,
            driver_mode: None,
            proxy: None,
            headless: false,
            demo: false,
            slow: false,
            uc: false,
            reuse_session: false,
            incognito: false,
            ad_block: false,
            esc_end: false,
            dashboard: false,
            html_report: None,
            allure_dir: None,
            cli_args: None,
            extra_env: None,
        }
    }

    #[test]
    fn unit_suite_appends_ignored_and_nocapture_when_include_ignored_is_set() {
        let mut req = base_request(TargetKind::UnitSuite);
        req.features = Some("testing".to_owned());
        req.filter = Some("my_test".to_owned());
        req.include_ignored = true;

        let (bin, args) = build_command(&req, None).expect("unit suite command");
        assert_eq!(bin, "cargo");
        assert_eq!(
            args,
            [
                "test",
                "--lib",
                "--features",
                "testing",
                "my_test",
                "--",
                "--ignored",
                "--nocapture",
            ]
        );
    }

    #[test]
    fn example_forwards_features_cli_args_and_browser_env_flags() {
        let mut req = base_request(TargetKind::Example);
        req.features = Some("mcp-server".to_owned());
        req.cli_args = Some(vec!["--browser".to_owned()]);
        req.browser = Some("firefox".to_owned());
        req.headless = true;
        req.ad_block = true;

        let (bin, args) = build_command(&req, None).expect("example command");
        assert_eq!(bin, "cargo");
        assert_eq!(
            args,
            [
                "run",
                "--example",
                "smoke",
                "--features",
                "mcp-server",
                "--",
                "--browser",
            ]
        );
        let env = collect_env(&req);
        assert!(env.contains(&("SB_BROWSER".to_owned(), "firefox".to_owned())));
        assert!(env.contains(&("SB_HEADLESS".to_owned(), "true".to_owned())));
        assert!(env.contains(&("SB_AD_BLOCK".to_owned(), "true".to_owned())));
    }

    #[test]
    fn extended_driver_mode_proxy_and_report_flags_map_to_sb_env() {
        let mut req = base_request(TargetKind::IntegrationTest);
        req.browser = Some("brave".to_owned());
        req.driver_mode = Some("cdp".to_owned());
        req.proxy = Some("http://127.0.0.1:8080".to_owned());
        req.esc_end = true;
        req.dashboard = true;
        req.html_report = Some("report.html".to_owned());
        req.allure_dir = Some("allure-results".to_owned());

        let env = collect_env(&req);
        assert!(env.contains(&("SB_BROWSER".to_owned(), "brave".to_owned())));
        assert!(env.contains(&("SB_MODE".to_owned(), "cdp".to_owned())));
        assert!(env.contains(&("SB_PROXY".to_owned(), "http://127.0.0.1:8080".to_owned())));
        assert!(env.contains(&("SB_ESC_END".to_owned(), "true".to_owned())));
        assert!(env.contains(&("SB_DASHBOARD".to_owned(), "true".to_owned())));
        assert!(env.contains(&("SB_HTML".to_owned(), "report.html".to_owned())));
        assert!(env.contains(&("SB_ALLURE_DIR".to_owned(), "allure-results".to_owned())));
    }
}
