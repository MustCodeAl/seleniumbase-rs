//! Ends a driver or browser this crate started when the program that started
//! it ends, also when that program is killed and has no chance to clean up.
//!
//! On Unix a small `/bin/sh` watcher starts first, as the leader of a new
//! process group, and the driver or browser joins that group. The watcher reads
//! a pipe whose other end this program holds and never writes to. When this
//! program ends, by any means, the system closes that end: the watcher's `read`
//! returns, and it sends `SIGTERM` to its whole group (the driver, the browser
//! the driver started, and their helpers), then `SIGKILL` two seconds later.
//! The watcher ignores the first signal and leads the group until it has sent
//! both, so the group's number cannot pass to other processes in between.
//!
//! Dropping an [`OrphanGuard`] closes the pipe too and so ends the group: keep
//! the guard exactly as long as the processes it guards. Where `/bin/sh` cannot
//! be started, and on Windows, nothing is watched and processes start as before.
//!
//! Without this, a test run that is interrupted leaves its browsers running.
//! On macOS one of them can then hold the profile the person uses, and the
//! Chrome they open closes at once, handing over to the hidden one.

#[cfg(unix)]
use std::process::{Child, Stdio};

/// The watcher's script. `kill 0` signals the watcher's own process group.
#[cfg(unix)]
const WATCHER: &str = "trap '' TERM; read -r _; kill -s TERM 0; sleep 2; kill -s KILL 0";

/// Keeps the processes started in its group alive while it lives, and ends
/// them when it is dropped or when this program ends.
#[derive(Debug)]
pub(crate) struct OrphanGuard {
    /// The watcher, `None` when it could not be started.
    #[cfg(unix)]
    watcher: Option<Child>,
}

/// Lightweight handle to an [`OrphanGuard`]'s process group that can move into
/// `spawn_blocking` closures while the [`OrphanGuard`] stays alive on the caller.
#[cfg(feature = "webdriver")]
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProcessGroup {
    #[cfg(unix)]
    id: Option<i32>,
}

#[cfg(feature = "webdriver")]
impl ProcessGroup {
    /// Puts the process `command` starts into the guarded group.
    pub(crate) fn enroll(self, command: &mut std::process::Command) {
        #[cfg(unix)]
        if let Some(group) = self.id {
            use std::os::unix::process::CommandExt as _;
            command.process_group(group);
        }
        #[cfg(not(unix))]
        let _ = command;
    }
}

impl OrphanGuard {
    /// Starts a watcher for the processes enrolled with [`enroll`](Self::enroll).
    pub(crate) fn start() -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            let watcher = std::process::Command::new("/bin/sh")
                .args(["-c", WATCHER])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .inspect_err(|error| {
                    tracing::debug!(%error, "no watcher: a launched process may outlive this program");
                })
                .ok();
            Self { watcher }
        }
        #[cfg(not(unix))]
        Self {}
    }

    /// A [`Copy`] handle to the guard's process group.
    #[cfg(feature = "webdriver")]
    pub(crate) fn process_group(&self) -> ProcessGroup {
        ProcessGroup {
            #[cfg(unix)]
            id: self.group(),
        }
    }

    /// The process group the guarded processes join, while a watcher runs.
    #[cfg(unix)]
    fn group(&self) -> Option<i32> {
        self.watcher
            .as_ref()
            .and_then(|watcher| i32::try_from(watcher.id()).ok())
    }

    /// Puts the process `command` starts into the guarded group.
    #[cfg(test)]
    pub(crate) fn enroll(&self, command: &mut std::process::Command) {
        #[cfg(unix)]
        if let Some(group) = self.group() {
            use std::os::unix::process::CommandExt as _;
            command.process_group(group);
        }
        #[cfg(not(unix))]
        let _ = command;
    }

    /// [`enroll`](Self::enroll) for a Tokio command.
    pub(crate) fn enroll_tokio(&self, command: &mut tokio::process::Command) {
        #[cfg(unix)]
        if let Some(group) = self.group() {
            command.process_group(group);
        }
        #[cfg(not(unix))]
        let _ = command;
    }

    /// Detaches the guarded processes so dropping this guard no longer terminates them.
    pub(crate) fn disarm(&mut self) {
        #[cfg(unix)]
        if let Some(mut watcher) = self.watcher.take() {
            // Send SIGKILL to the watcher PID only (never its process group) while
            // keeping `watcher.stdin` open until it is reaped so `read` cannot wake
            // and signal the enrolled children.
            if let Err(error) = watcher.kill() {
                tracing::debug!(%error, "orphan guard watcher already exited before disarm");
            }
            if let Err(error) = watcher.wait() {
                tracing::debug!(%error, "orphan guard watcher wait failed after disarm");
            }
            drop(watcher);
        }
    }
}

impl Drop for OrphanGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(mut watcher) = self.watcher.take() {
            // Closing the pipe tells the watcher to end the group.
            drop(watcher.stdin.take());
            // Collect its exit status once it is done, so it leaves no zombie.
            std::thread::spawn(move || {
                let _ = watcher.wait();
            });
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::process::ExitStatusExt as _;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};

    use super::*;

    /// Whether a process with this id still runs (a zombie counts as gone).
    fn running(pid: u32) -> bool {
        Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .is_ok_and(|out| {
                let stat = String::from_utf8_lossy(&out.stdout);
                !stat.trim().is_empty() && !stat.trim_start().starts_with('Z')
            })
    }

    fn wait_ready(child: &mut std::process::Child) {
        use std::io::{BufRead, BufReader};
        let mut reader = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut line = String::new();
        reader.read_line(&mut line).expect("read readiness line");
        assert_eq!(line.trim(), "ready");
    }

    async fn wait_ready_async(child: &mut tokio::process::Child) {
        let mut reader = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(10), reader.read_line(&mut line))
            .await
            .expect("child printed ready within 10 s")
            .expect("read readiness line");
        assert_eq!(line.trim(), "ready");
    }

    #[test]
    fn a_guarded_process_runs_until_the_guard_is_dropped() {
        let guard = OrphanGuard::start();
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "echo ready; exec sleep 30"])
            .stdout(Stdio::piped());
        guard.enroll(&mut command);
        let mut child = command.spawn().expect("spawn task or process");
        let pid = child.id();

        wait_ready(&mut child);
        assert!(running(pid), "the guarded process started and runs");

        drop(guard);
        let _ = child.wait();
        assert!(!running(pid), "dropping the guard ended the process");
    }

    #[test]
    fn a_disarmed_guard_leaves_its_process_running() {
        let mut guard = OrphanGuard::start();
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "echo ready; exec sleep 30"])
            .stdout(Stdio::piped());
        guard.enroll(&mut command);
        let mut child = command.spawn().expect("spawn guarded child");
        let pid = child.id();

        wait_ready(&mut child);
        assert!(running(pid), "the guarded process started and runs");

        guard.disarm();
        drop(guard);
        assert!(
            child.try_wait().expect("poll child status").is_none() && running(pid),
            "dropping a disarmed guard must leave its process running"
        );

        child.kill().expect("kill test child");
        let status = child.wait().expect("reap test child");
        assert!(!status.success(), "killed child should not exit cleanly");
    }

    #[tokio::test]
    async fn a_process_that_ignores_the_polite_signal_is_killed() {
        let guard = OrphanGuard::start();
        let mut command = tokio::process::Command::new("/bin/sh");
        command
            .args(["-c", "trap '' TERM; echo ready; exec sleep 30"])
            .stdout(Stdio::piped());
        guard.enroll_tokio(&mut command);
        let mut child = command.spawn().expect("spawn task or process");
        let pid = child.id().expect("spawned child has pid");
        wait_ready_async(&mut child).await;

        drop(guard);
        assert!(
            tokio::time::timeout(Duration::from_secs(1), child.wait())
                .await
                .is_err(),
            "it was given time before SIGKILL"
        );
        let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
            .await
            .expect("watcher sends SIGKILL after the grace window")
            .expect("wait for killed child");
        assert_eq!(status.signal(), Some(9), "forced with SIGKILL");
        assert!(!running(pid));
    }

    /// The case the guard exists for: the program that started the process is
    /// killed outright. A child copy of this test binary plays that program: it
    /// starts a guarded `sleep`, prints its id and is then killed with SIGKILL.
    #[tokio::test]
    async fn a_killed_parent_takes_its_guarded_processes_with_it() {
        let exe = std::env::current_exe().expect("read current executable path");
        let mut parent = tokio::process::Command::new(exe)
            .args([
                "--exact",
                "common::orphan_guard::tests::helper_parent",
                "--ignored",
                "--nocapture",
            ])
            .env("SB_ORPHAN_GUARD_HELPER", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn task or process");

        let mut out = parent.stdout.take().expect("expected Some value to take");
        let mut stderr = parent.stderr.take().expect("expected Some value to take");
        let pid = match tokio::time::timeout(Duration::from_secs(60), read_pid(&mut out)).await {
            Ok(Ok(pid)) => pid,
            outcome => {
                let _ = parent.kill().await;
                let mut errors = String::new();
                let _ = stderr.read_to_string(&mut errors).await;
                let seen = match outcome {
                    Ok(Err(seen)) => seen,
                    Err(_) => String::from("[timed out waiting for pid]"),
                    Ok(Ok(_)) => unreachable!(),
                };
                panic!("the helper printed no process id\nstdout:\n{seen}\nstderr:\n{errors}");
            }
        };
        assert!(running(pid), "the helper's guarded process runs");

        parent.kill().await.expect("kill should succeed");
        // The guarded `sleep` inherits `parent`'s stderr while the watcher uses
        // `/dev/null`, so EOF on `stderr` signals that the guarded child exited.
        let gone = tokio::time::timeout(Duration::from_secs(5), async {
            let mut buf = Vec::new();
            let _ = stderr.read_to_end(&mut buf).await;
            while running(pid) {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(
            gone.is_ok(),
            "the guarded process outlived the killed program that started it"
        );
    }

    /// The id the helper prints, or everything it printed when it printed none.
    async fn read_pid(out: &mut (impl tokio::io::AsyncRead + Unpin)) -> Result<u32, String> {
        let mut reader = BufReader::new(out);
        let mut seen = String::new();
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line).await {
                Ok(0) => break,
                Ok(_) => {
                    seen.push_str(&line);
                    if let Some(pid) = line.trim().strip_prefix("guarded=") {
                        return pid.parse().map_err(|_| seen.clone());
                    }
                }
                // Another test in this binary signals the process (the
                // shutdown test sends it SIGINT and SIGTERM), which can
                // interrupt the read.
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    seen.push_str(&format!("\n[read failed: {error}]"));
                    break;
                }
            }
        }
        Err(seen)
    }

    /// Run only as the helper of the test above: starts a guarded `sleep`,
    /// prints its id and waits to be killed.
    #[test]
    #[ignore = "a helper process for a_killed_parent_takes_its_guarded_processes_with_it"]
    fn helper_parent() {
        if std::env::var_os("SB_ORPHAN_GUARD_HELPER").is_none() {
            return;
        }
        let guard = OrphanGuard::start();
        let mut command = Command::new("sleep");
        command.arg("60").stdout(Stdio::null());
        guard.enroll(&mut command);
        let mut child = command.spawn().expect("spawn task or process");
        println!("guarded={}", child.id());
        let _ = child.wait();
        drop(guard);
    }
}
