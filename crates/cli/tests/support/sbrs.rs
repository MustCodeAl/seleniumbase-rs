//! Runs the real `sbrs` binary in a folder of its own, with an `SB_*`
//! environment that holds only what a test sets.

use std::path::Path;
use std::process::{Command, Output};

/// The binary under test.
pub const SBRS: &str = env!("CARGO_BIN_EXE_sbrs");

/// A command that runs `program` in `dir` with every `SB_*` variable of the
/// host removed, so the machine's own cannot leak into a test, then `env` set.
pub fn command_in(program: &str, dir: &Path, env: &[(&str, &str)]) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(dir)
        .env_remove("NO_COLOR")
        .env_remove("RUST_LOG")
        .env("SB_LOG_LEVEL", "error");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("SB_") {
            command.env_remove(name);
        }
    }
    // Keep offline CLI tests isolated from the host user's shared driver cache
    // unless a test explicitly sets `SB_DRIVERS_CACHE_DIR` in `env`.
    command.env("SB_DRIVERS_CACHE_DIR", "");
    for (name, value) in env {
        command.env(name, value);
    }
    command
}

/// Runs `sbrs args...` in `dir` with `env` set and waits for it.
pub fn run(dir: &Path, env: &[(&str, &str)], args: &[&str]) -> Output {
    command_in(SBRS, dir, env)
        .args(args)
        .output()
        .expect("sbrs runs")
}

/// What the process wrote to standard output.
pub fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// What the process wrote to standard error.
pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
