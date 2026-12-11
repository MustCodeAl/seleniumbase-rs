//! Error type shared across `sbrs-mcp` install, environment detection, and external commands.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

/// Failure returned while inspecting the host environment, reading an existing client config,
/// or running a client CLI command.
#[derive(Debug)]
pub enum InstallError {
    /// Home directory could not be determined from the environment.
    MissingHomeDir,
    /// Reading the process working directory failed.
    CurrentDir(io::Error),
    /// Resolving the current executable path failed.
    CurrentExe(io::Error),
    /// Canonicalizing the executable path failed.
    CanonicalizeExe {
        /// Path that failed to canonicalize.
        path: PathBuf,
        /// Underlying filesystem error.
        source: io::Error,
    },
    /// Reading or parsing an existing JSON or TOML client config failed.
    ConfigRead(String),
    /// Spawning an external client CLI failed.
    CommandSpawn {
        /// Human-readable command line that failed to launch.
        command: String,
        /// Underlying spawn error.
        source: io::Error,
    },
    /// An external client CLI exited with a non-zero status.
    CommandFailed {
        /// Human-readable command line that failed.
        command: String,
        /// Non-zero exit status reported by the child process.
        status: ExitStatus,
        /// First non-empty stderr or stdout diagnostic from the child process.
        detail: String,
    },
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingHomeDir => f.write_str("cannot find the home folder"),
            Self::CurrentDir(source) => write!(f, "cannot read the current folder: {source:#}"),
            Self::CurrentExe(source) => {
                write!(f, "cannot find the path of this program: {source:#}")
            }
            Self::CanonicalizeExe { path, source } => {
                write!(f, "cannot resolve {}: {source:#}", path.display())
            }
            Self::ConfigRead(message) => f.write_str(message),
            Self::CommandSpawn { command, source } => {
                write!(f, "cannot run `{command}`: {source:#}")
            }
            Self::CommandFailed {
                command,
                status,
                detail,
            } => write!(f, "`{command}` exited with {status}: {detail}"),
        }
    }
}

impl std::error::Error for InstallError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CurrentDir(source)
            | Self::CurrentExe(source)
            | Self::CanonicalizeExe { source, .. }
            | Self::CommandSpawn { source, .. } => Some(source),
            Self::MissingHomeDir | Self::ConfigRead(_) | Self::CommandFailed { .. } => None,
        }
    }
}
