//! Unified typed error for `sbrs-desktop` Tauri commands and subprocess management.

use std::path::PathBuf;

use serde::Serialize;
use thiserror::Error;

use crate::discovery::DiscoveryError;

/// Typed error returned by `sbrs-desktop` Tauri commands and runner operations.
///
/// Serializes to its human-readable [`Display`](std::fmt::Display) message so the
/// frontend IPC wire format remains a plain error string while Rust code preserves
/// the full [`std::error::Error::source`] chain.
#[derive(Debug, Error)]
pub enum DesktopError {
    /// Workspace discovery or path-safety failure.
    #[error(transparent)]
    Discovery(#[from] DiscoveryError),
    /// Filesystem operation failed on a specific path.
    #[error("failed to {action} {}: {source}", path.display())]
    Io {
        /// Short verb describing the attempted operation (`read`, `write`, `create`, `iterate`, `inspect`).
        action: &'static str,
        /// Path involved in the failure.
        path: PathBuf,
        /// Underlying OS I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Background blocking task failed to join.
    #[error("background task failed: {0}")]
    TaskJoin(#[from] tokio::task::JoinError),
    /// Failed to spawn a child process.
    #[error("failed to spawn `{program}`: {source}")]
    Spawn {
        /// Executable name or path.
        program: String,
        /// Underlying OS spawn error.
        #[source]
        source: std::io::Error,
    },
    /// Failed to terminate an active child process.
    #[error("failed to kill process: {0}")]
    Kill(#[source] std::io::Error),
    /// Caller-supplied request or input was invalid, or a conflicting run is active.
    #[error("{0}")]
    InvalidRequest(String),
}

impl DesktopError {
    /// Constructs an [`Self::Io`] error preserving the underlying [`std::io::Error`].
    pub(crate) fn io(
        action: &'static str,
        path: impl Into<PathBuf>,
        source: std::io::Error,
    ) -> Self {
        Self::Io {
            action,
            path: path.into(),
            source,
        }
    }
}

impl Serialize for DesktopError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}
