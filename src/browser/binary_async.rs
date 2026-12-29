//! Async Tokio wrappers for synchronous filesystem binary discovery in [`crate::base::binaries`].

use std::path::PathBuf;

use crate::base::binaries::{downloaded_driver, downloaded_executable, find_executable, locate};
use crate::base::kind::Browser;

async fn blocking_lookup<F>(task: &'static str, work: F) -> Option<PathBuf>
where
    F: FnOnce() -> Option<PathBuf> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(%error, task, "binary discovery task failed");
            None
        }
    }
}

/// Async wrapper around [`downloaded_executable`] on Tokio's blocking pool.
pub(crate) async fn downloaded_executable_async(
    browser: Browser,
    root: PathBuf,
) -> Option<PathBuf> {
    blocking_lookup("downloaded_executable", move || {
        downloaded_executable(browser, &root)
    })
    .await
}

/// Async wrapper around [`find_executable`] on Tokio's blocking pool.
pub(crate) async fn find_executable_async(
    dir: PathBuf,
    names: &'static [&'static str],
) -> Option<PathBuf> {
    blocking_lookup("find_executable", move || find_executable(&dir, names)).await
}

/// Async wrapper around [`locate`] on Tokio's blocking pool.
pub(crate) async fn locate_async(browser: Browser) -> Option<PathBuf> {
    blocking_lookup("locate", move || locate(browser)).await
}

/// Async wrapper around [`downloaded_driver`] on Tokio's blocking pool.
pub(crate) async fn downloaded_driver_async(
    root: PathBuf,
    prefix: &'static str,
    names: &'static [&'static str],
) -> Option<PathBuf> {
    blocking_lookup("downloaded_driver", move || {
        downloaded_driver(&root, prefix, names)
    })
    .await
}
