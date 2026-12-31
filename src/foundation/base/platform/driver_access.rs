//! Making a chromedriver start when the operating system refuses it.
//!
//! A driver can be refused for three reasons, and each has a fix here:
//!
//! * It is not executable: a copy that lost its mode, or an archive that did
//!   not keep it. The owner's execute bit is set, and group and other get it
//!   only where they can already read.
//! * On macOS it carries the `com.apple.quarantine` flag that Gatekeeper puts
//!   on downloaded files. The flag is removed.
//! * On macOS its code signature no longer matches its contents, which is what
//!   patching a signed binary does. Apple Silicon kills such a program as it
//!   starts, so it is signed again ad hoc (`codesign --force --sign -`).
//!
//! Only the file you name is changed.
//!
//! # Examples
//!
//! ```no_run
//! use std::path::Path;
//! use seleniumbase_rs::browser::driver_access::{make_runnable, CodeSignature};
//!
//! # fn main() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! let repairs = make_runnable(Path::new("downloaded_drivers/chromedriver"), CodeSignature::Keep)?;
//! if repairs.any() {
//!     println!("fixed: {repairs:?}");
//! }
//! # Ok(())
//! # }
//! ```

use std::fs;
use std::path::Path;
use std::process::{Child, Command, ExitStatus};

use crate::error::SeleniumBaseError;

/// The flag macOS puts on files that came from the internet.
#[cfg(target_os = "macos")]
const QUARANTINE: &str = "com.apple.quarantine";

/// What [`make_runnable`] does about the code signature of a binary.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum CodeSignature {
    /// Leave the signature as it is: the right choice for a file that was only
    /// copied or unpacked.
    #[default]
    Keep,
    /// On macOS, sign the binary again ad hoc; do that after changing its
    /// bytes. Everywhere else this is the same as [`Keep`](Self::Keep).
    Resign,
}

/// What [`make_runnable`] had to change.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Repairs {
    /// The execute permission was missing and was added.
    pub made_executable: bool,
    /// The macOS quarantine flag was present and was removed.
    pub quarantine_removed: bool,
    /// The binary was signed again (macOS only, and only when asked).
    pub signed: bool,
}

impl Repairs {
    /// Whether anything was changed.
    #[must_use]
    pub fn any(self) -> bool {
        self.made_executable || self.quarantine_removed || self.signed
    }
}

impl std::fmt::Display for Repairs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut first = true;
        for (applied, label) in [
            (self.made_executable, "chmod+x"),
            (self.quarantine_removed, "unquarantined"),
            (self.signed, "signed"),
        ] {
            if applied {
                if !first {
                    f.write_str(",")?;
                }
                f.write_str(label)?;
                first = false;
            }
        }
        if first {
            f.write_str("none")?;
        }
        Ok(())
    }
}

/// Makes `path` something the system will start.
///
/// With [`CodeSignature::Resign`], on macOS the binary is signed again ad hoc; do that after
/// changing its bytes. Everywhere else the signature is left alone.
///
/// # Errors
///
/// Returns an error if the file cannot be inspected or its permissions changed,
/// or if `codesign` is asked for and fails.
pub fn make_runnable(path: &Path, signature: CodeSignature) -> Result<Repairs, SeleniumBaseError> {
    let repairs = Repairs {
        made_executable: make_executable(path)?,
        quarantine_removed: remove_quarantine(path),
        signed: signature == CodeSignature::Resign && ad_hoc_sign(path)?,
    };
    if repairs.any() {
        tracing::info!(path = %path.display(), repairs = %repairs, "repaired a driver the system would not start");
    }
    Ok(repairs)
}

/// Async wrapper around [`make_runnable`] for callers on a Tokio runtime.
#[cfg(feature = "webdriver")]
pub(crate) async fn make_runnable_async(
    path: std::path::PathBuf,
    signature: CodeSignature,
) -> Result<Repairs, SeleniumBaseError> {
    let binary = path.display().to_string();
    tokio::task::spawn_blocking(move || make_runnable(&path, signature))
        .await
        .map_err(|error| {
            SeleniumBaseError::new(
                crate::error::ErrorKind::BrowserLaunch {
                    binary,
                    reason: "driver repair task failed".to_owned(),
                },
                error,
            )
        })?
}

/// Whether the system ended the program itself (`SIGKILL`) rather than the
/// program exiting.
///
/// This is how macOS refuses a binary with a bad signature or the quarantine
/// flag: it is killed before it can print anything.
#[must_use]
pub fn killed_by_the_system(status: ExitStatus) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal() == Some(9)
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        false
    }
}

/// Starts `binary`, configured by `configure`, and if the system says
/// permission was denied, repairs the file once and tries again.
///
/// A program killed just after it starts cannot be seen from here; use
/// [`killed_by_the_system`] on its exit status and call [`make_runnable`] with
/// [`CodeSignature::Resign`].
///
/// # Errors
///
/// Returns [`ErrorKind::BrowserLaunch`](crate::ErrorKind::BrowserLaunch) if the program cannot be
/// started even after the repair.
pub fn spawn_repairing(
    binary: &Path,
    configure: impl Fn(&mut Command),
) -> Result<Child, SeleniumBaseError> {
    let spawn = || {
        let mut command = Command::new(binary);
        configure(&mut command);
        command.spawn()
    };
    let launch_error = |error: std::io::Error| {
        SeleniumBaseError::browser_launch(
            binary.display().to_string(),
            format!("failed to spawn: {error}"),
        )
    };
    match spawn() {
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            make_runnable(binary, CodeSignature::Keep)?;
            spawn().map_err(launch_error)
        }
        other => other.map_err(launch_error),
    }
}

/// Async wrapper around [`spawn_repairing`] on Tokio's blocking pool so
/// permission repairs and synchronous spawns never stall an async worker.
#[cfg(feature = "webdriver")]
pub(crate) async fn spawn_repairing_async(
    binary: std::path::PathBuf,
    configure: impl Fn(&mut Command) + Send + Sync + 'static,
) -> Result<Child, SeleniumBaseError> {
    let label = binary.display().to_string();
    tokio::task::spawn_blocking(move || spawn_repairing(&binary, configure))
        .await
        .map_err(|error| {
            SeleniumBaseError::new(
                crate::error::ErrorKind::BrowserLaunch {
                    binary: label,
                    reason: "driver spawn task failed".to_owned(),
                },
                error,
            )
        })?
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<bool, SeleniumBaseError> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path)?.permissions();
    let mode = permissions.mode();
    // The owner always; group and other only where they may already read.
    let wanted = mode | 0o100 | ((mode & 0o044) >> 2);
    if wanted == mode {
        return Ok(false);
    }
    permissions.set_mode(wanted);
    fs::set_permissions(path, permissions)?;
    Ok(true)
}

#[cfg(not(unix))]
fn make_executable(path: &Path) -> Result<bool, SeleniumBaseError> {
    fs::metadata(path)?;
    Ok(false)
}

#[cfg(target_os = "macos")]
fn remove_quarantine(path: &Path) -> bool {
    let succeeded = |args: [&str; 2]| {
        Command::new("xattr")
            .args(args)
            .arg(path)
            .output()
            .is_ok_and(|output| output.status.success())
    };
    succeeded(["-p", QUARANTINE]) && succeeded(["-d", QUARANTINE])
}

#[cfg(not(target_os = "macos"))]
fn remove_quarantine(_path: &Path) -> bool {
    false
}

#[cfg(target_os = "macos")]
fn ad_hoc_sign(path: &Path) -> Result<bool, SeleniumBaseError> {
    let output = Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(path)
        .output()
        .map_err(|error| {
            SeleniumBaseError::new(
                crate::error::ErrorKind::BrowserLaunch {
                    binary: path.display().to_string(),
                    reason: "could not run codesign".to_owned(),
                },
                error,
            )
        })?;
    if output.status.success() {
        Ok(true)
    } else {
        Err(SeleniumBaseError::browser_launch(
            path.display().to_string(),
            format!(
                "codesign could not sign the driver again: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ))
    }
}

#[cfg(not(target_os = "macos"))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "matches the macOS ad_hoc_sign signature"
)]
fn ad_hoc_sign(_path: &Path) -> Result<bool, SeleniumBaseError> {
    Ok(false)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &Path, mode: u32) -> std::path::PathBuf {
        let path = dir.join("driver");
        fs::write(&path, "#!/bin/sh\nexit 0\n").expect("write test file");
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("set file permissions");
        path
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path)
            .expect("read file metadata")
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn a_driver_without_the_execute_bit_is_made_executable_once() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = script(dir.path(), 0o644);

        let first =
            make_runnable(&path, CodeSignature::Keep).expect("make runnable should succeed");
        assert!(first.made_executable);
        assert_eq!(mode(&path), 0o755);

        let second =
            make_runnable(&path, CodeSignature::Keep).expect("make runnable should succeed");
        assert!(!second.made_executable, "nothing was left to fix");
    }

    #[test]
    fn group_and_other_get_execute_only_where_they_can_read() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = script(dir.path(), 0o640);
        make_runnable(&path, CodeSignature::Keep).expect("make runnable should succeed");
        assert_eq!(mode(&path), 0o750);
    }

    #[test]
    fn a_script_that_lost_its_execute_bit_is_repaired_and_started() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = script(dir.path(), 0o644);
        let refused = Command::new(&path).spawn().expect_err("spawn should fail");
        assert_eq!(refused.kind(), std::io::ErrorKind::PermissionDenied);

        let mut child = spawn_repairing(&path, |_| {}).expect("repaired, then started");
        assert!(child.wait().expect("wait for completion").success());
    }

    #[test]
    fn a_driver_that_is_not_there_is_a_launch_error() {
        let error = spawn_repairing(Path::new("/no/such/driver"), |_| {})
            .expect_err("spawn repairing should fail");
        assert!(error.to_string().contains("/no/such/driver"), "{error}");
    }

    #[test]
    fn only_a_kill_by_the_system_counts_as_a_refusal() {
        let killed = Command::new("sh")
            .args(["-c", "kill -9 $$"])
            .status()
            .expect("wait for child process");
        assert!(killed_by_the_system(killed));
        let exited = Command::new("sh")
            .args(["-c", "exit 3"])
            .status()
            .expect("wait for child process");
        assert!(!killed_by_the_system(exited));
    }

    /// Changes a byte of a signed program the loader reads at start-up, so its
    /// signature no longer matches and macOS kills it.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_program_macos_kills_for_its_signature_runs_again_after_signing_it() {
        // A copy of this test program: a single-architecture Mach-O that the
        // linker signed. (System binaries are universal, so their first bytes
        // are a table of architectures, not a Mach-O header.)
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("driver-copy");
        fs::copy(
            std::env::current_exe().expect("read current executable path"),
            &path,
        )
        .expect("copy file");
        let mut bytes = fs::read(&path).expect("read file bytes");
        // The `reserved` field of the Mach-O header, which nothing reads, but
        // which is covered by the signature of the first page.
        bytes[28] ^= 0xff;
        fs::write(&path, bytes).expect("write test file");

        let tampered = Command::new(&path)
            .arg("--help")
            .output()
            .expect("run child process");
        if killed_by_the_system(tampered.status) {
            let repairs =
                make_runnable(&path, CodeSignature::Resign).expect("make runnable should succeed");
            assert!(repairs.signed);
        } else {
            assert!(
                tampered.status.success(),
                "tampered binary neither killed nor succeeded: {:?}",
                tampered.status
            );
            make_runnable(&path, CodeSignature::Resign).expect("make runnable should succeed");
        }
        let again = Command::new(&path)
            .arg("--help")
            .output()
            .expect("run child process");
        assert!(
            again.status.success(),
            "still refused after signing: {:?}",
            again.status
        );
    }
}
