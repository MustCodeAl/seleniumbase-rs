//! Running `Xvfb`, the virtual X display a headed browser opens its window on
//! when the machine has no screen.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::base::binaries::Platform;
use crate::base::options::VirtualDisplay;
use crate::error::SeleniumBaseError;

/// Where X servers put their sockets.
const SOCKET_DIR: &str = "/tmp/.X11-unix";

/// The display numbers tried, lowest first. Real servers sit at 0 and a little
/// above; 99 is the number Xvfb tools conventionally start from.
const FIRST_DISPLAY: u32 = 99;
const LAST_DISPLAY: u32 = 199;

/// How long `Xvfb` may take to open its socket.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether a browser opens a window, which decides if a virtual display is of
/// use to it (see [`wanted`]).
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum BrowserWindow {
    /// The browser opens a window on a screen. The default.
    #[default]
    Headed,
    /// The browser draws nothing, so it needs no screen.
    Headless,
}

impl BrowserWindow {
    /// [`Headless`](Self::Headless) when `headless` is set, else
    /// [`Headed`](Self::Headed): how a session's `headless` setting is read.
    #[must_use]
    pub const fn from_headless(headless: bool) -> Self {
        if headless {
            Self::Headless
        } else {
            Self::Headed
        }
    }
}

/// Whether a session with these settings should start a virtual display:
/// only on Linux (`platform`, as [`Platform::current`] gives it), and only for a browser with a window.
///
/// This is Python SeleniumBase's rule for `--xvfb`: it needs Xvfb, which only
/// Linux has, and a headless browser draws nothing.
#[must_use]
pub fn wanted(
    display: Option<VirtualDisplay>,
    window: BrowserWindow,
    platform: Option<Platform>,
) -> bool {
    display.is_some() && platform == Some(Platform::Linux) && window == BrowserWindow::Headed
}

/// The lowest display number in the range that `taken` does not report as used.
#[must_use]
pub fn first_free_display(taken: &dyn Fn(u32) -> bool) -> Option<u32> {
    (FIRST_DISPLAY..=LAST_DISPLAY).find(|&number| !taken(number))
}

/// A running `Xvfb`, stopped when this value is dropped.
///
/// `Child::wait` blocks. A current Tokio runtime reaps the process on its
/// blocking pool, so a worker is not stalled. With no runtime, this thread waits.
#[derive(Debug)]
pub struct XvfbProcess {
    child: Option<Child>,
    display: String,
}

impl XvfbProcess {
    /// Starts `Xvfb` for `screen` on the first free display number and waits
    /// until it accepts connections.
    ///
    /// # Errors
    ///
    /// Returns an error if `Xvfb` is not installed, if every display number is
    /// taken, or if it exits or fails to open its socket within ten seconds.
    pub fn start(screen: VirtualDisplay) -> Result<Self, SeleniumBaseError> {
        let binary = which::which("Xvfb").map_err(|error| {
            SeleniumBaseError::browser_launch(
                "Xvfb",
                "Xvfb is not installed or not on the PATH; install it (on Debian or Ubuntu: \
                 apt install xvfb), or run headless",
            )
            .with_source(error)
        })?;
        Self::start_with(&binary, Path::new(SOCKET_DIR), Path::new("/tmp"), screen)
    }

    /// [`start`](Self::start) with the program, the folder X servers keep their
    /// sockets in, and the folder of their lock files named.
    pub(crate) fn start_with(
        binary: &Path,
        socket_dir: &Path,
        lock_dir: &Path,
        screen: VirtualDisplay,
    ) -> Result<Self, SeleniumBaseError> {
        // Python raises a screen smaller than 1024x768 to that size.
        let requested = screen;
        let screen = screen.clamped();
        if screen != requested {
            tracing::info!(
                "the virtual display {requested} is smaller than {}; using {screen}",
                VirtualDisplay::MINIMUM
            );
        }

        let number = first_free_display(&|number| {
            socket_dir.join(format!("X{number}")).exists()
                || lock_dir.join(format!(".X{number}-lock")).exists()
        })
        .ok_or_else(|| {
            SeleniumBaseError::browser_launch(
                binary.display().to_string(),
                format!("every display from :{FIRST_DISPLAY} to :{LAST_DISPLAY} is in use"),
            )
        })?;
        let binary_text = binary.display().to_string();
        let mut child = Command::new(binary)
            .args(screen.xvfb_args(number))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| {
                SeleniumBaseError::browser_launch(
                    &binary_text,
                    format!("failed to spawn: {error:#}"),
                )
                .with_source(error)
            })?;

        let socket: PathBuf = socket_dir.join(format!("X{number}"));
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            if socket.exists() {
                break;
            }
            if let Ok(Some(status)) = child.try_wait() {
                return Err(SeleniumBaseError::browser_launch(
                    binary_text,
                    format!("Xvfb exited as it started ({status})"),
                ));
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(SeleniumBaseError::browser_launch(
                    binary_text,
                    format!(
                        "Xvfb did not open {} within {STARTUP_TIMEOUT:?}",
                        socket.display()
                    ),
                ));
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(Self {
            child: Some(child),
            display: format!(":{number}"),
        })
    }

    /// The display to give a browser, such as `:99` (the `DISPLAY` variable).
    #[must_use]
    pub fn display(&self) -> &str {
        &self.display
    }

    /// Stops the server. It is also stopped when the value is dropped.
    ///
    /// On a Tokio runtime the blocking wait runs on the blocking pool.
    pub fn stop(&mut self) {
        if let Some(child) = self.child.take() {
            reap_child(child);
        }
    }
}

impl Drop for XvfbProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Ends `child` and reaps it.
///
/// `Child::wait` blocks. A current Tokio runtime reaps on its blocking pool, so a
/// worker is not stalled. With no runtime, this thread waits, and dropping the
/// handle still ends the process before it returns.
pub(crate) fn reap_child(mut child: Child) {
    let _ = child.kill();
    hand_off(move || {
        let _ = child.wait();
    });
}

/// Runs `wait` now, or on the runtime's blocking pool when one is current.
///
/// `tokio::task::spawn_blocking` panics outside a runtime. [`Handle::try_current`]
/// returns that absence, so a drop with no runtime still reaps before it returns.
/// Dropping the [`JoinHandle`] detaches the wait. It is not cancelled, and a
/// `spawn_blocking` task cannot be aborted once it has started.
///
/// [`Handle::try_current`]: tokio::runtime::Handle::try_current
/// [`JoinHandle`]: tokio::task::JoinHandle
fn hand_off(wait: impl FnOnce() + Send + 'static) {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => drop(handle.spawn_blocking(wait)),
        Err(_outside_a_runtime) => wait(),
    }
}

#[cfg(test)]
mod hand_off_tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::hand_off;

    /// On a current runtime the wait must still be blocked when `hand_off` returns.
    #[tokio::test(flavor = "current_thread")]
    async fn a_wait_on_a_runtime_is_not_finished_when_hand_off_returns() {
        let (gate_tx, gate_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        hand_off(move || {
            match gate_rx.recv_timeout(Duration::from_millis(500)) {
                Ok(()) => {}
                Err(error) => eprintln!("hand_off gate timeout/disconnect in test: {error}"),
            }
            if let Err(error) = done_tx.send(()) {
                eprintln!("hand_off done receiver dropped in test: {error}");
            }
        });
        assert!(
            done_rx.try_recv().is_err(),
            "the wait finished before hand_off returned"
        );
        let _ = gate_tx.send(());
        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("the blocking pool never finished the wait");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_display_is_started_only_on_linux_for_a_browser_with_a_window() {
        let screen = Some(VirtualDisplay::default());
        let linux = Some(Platform::Linux);
        assert!(wanted(screen, BrowserWindow::Headed, linux));
        assert!(
            !wanted(screen, BrowserWindow::Headless, linux),
            "headless draws nothing"
        );
        for other in [Some(Platform::MacOs), Some(Platform::Windows), None] {
            assert!(
                !wanted(screen, BrowserWindow::Headed, other),
                "only Linux has Xvfb: {other:?}"
            );
        }
        assert!(!wanted(None, BrowserWindow::Headed, linux), "not asked for");
    }

    #[test]
    fn a_headless_setting_is_read_as_a_window_kind() {
        assert_eq!(BrowserWindow::from_headless(true), BrowserWindow::Headless);
        assert_eq!(BrowserWindow::from_headless(false), BrowserWindow::Headed);
        assert_eq!(BrowserWindow::default(), BrowserWindow::Headed);
    }

    #[test]
    fn the_first_number_not_in_use_is_chosen() {
        assert_eq!(first_free_display(&|_| false), Some(99));
        assert_eq!(first_free_display(&|number| number < 103), Some(103));
        assert_eq!(first_free_display(&|_| true), None);
    }

    /// A script standing in for Xvfb: it reads the display number from its first
    /// argument, creates that display's socket in `socket_dir`, and stays.
    #[cfg(unix)]
    fn fake_xvfb(dir: &Path, socket_dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("Xvfb");
        let script = format!(
            "#!/bin/sh\nn=\"${{1#:}}\"\n: > '{}'/X$n\nexec sleep 30\n",
            socket_dir.display()
        );
        std::fs::write(&path, script).expect("write test file");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("set file permissions");
        // The first run of a freshly written script can be slow on macOS.
        let _ = Command::new(&path).arg(":0").output();
        path
    }

    #[cfg(unix)]
    #[test]
    fn xvfb_is_started_on_a_free_display_and_stopped_with_its_value() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let sockets = dir.path().join("sockets");
        std::fs::create_dir_all(&sockets).expect("create directory");
        let xvfb = fake_xvfb(dir.path(), &sockets);
        // :99 and :100 are taken, by a socket and by a lock file.
        std::fs::write(sockets.join("X99"), b"").expect("write test file");
        std::fs::write(dir.path().join(".X100-lock"), b"").expect("write test file");

        let mut process =
            XvfbProcess::start_with(&xvfb, &sockets, dir.path(), VirtualDisplay::new(800, 600))
                .expect("XvfbProcess::start_with should succeed");
        assert_eq!(process.display(), ":101");
        assert!(sockets.join("X101").exists());
        let pid = process.child.as_ref().expect("started").id();
        assert!(
            process
                .child
                .as_mut()
                .expect("started")
                .try_wait()
                .expect("try_wait")
                .is_none(),
            "it is running"
        );

        process.stop();
        let still_running = std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        assert!(!still_running, "it was stopped");
    }

    #[cfg(unix)]
    #[test]
    fn an_xvfb_that_exits_at_once_is_an_error_that_names_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("Xvfb");
        std::fs::write(&path, "#!/bin/sh\nexit 3\n").expect("write test file");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("set file permissions");
        let _ = Command::new(&path).output();

        let error =
            XvfbProcess::start_with(&path, dir.path(), dir.path(), VirtualDisplay::default())
                .expect_err("XvfbProcess::start_with should fail");
        assert!(error.to_string().contains("exited"), "{error}");
    }

    #[test]
    fn a_missing_program_is_a_launch_error() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let error = XvfbProcess::start_with(
            Path::new("/no/such/Xvfb"),
            dir.path(),
            dir.path(),
            VirtualDisplay::default(),
        )
        .expect_err("XvfbProcess::start_with should fail");
        assert!(error.to_string().contains("/no/such/Xvfb"), "{error}");
    }
}
