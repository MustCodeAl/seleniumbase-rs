//! Sizing, retirement, timeout options, and activity snapshots for [`BrowserPool`].

use std::time::Duration;

#[cfg(doc)]
use super::BrowserPool;
use crate::error::SeleniumBaseError;

/// How a [`BrowserPool`] is sized and when it gives up waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolOptions {
    pub(super) max_browsers: usize,
    pub(super) contexts_per_browser: usize,
    pub(super) retire_after: usize,
    pub(super) acquire_timeout: Duration,
}

impl PoolOptions {
    /// A builder holding the defaults: 2 browsers, 4 contexts each, retired
    /// after 100 leases, with a 60 second wait.
    #[must_use]
    pub fn builder() -> PoolOptionsBuilder {
        PoolOptionsBuilder::default()
    }

    /// Most Chrome processes at once.
    #[must_use]
    pub fn max_browsers(&self) -> usize {
        self.max_browsers
    }

    /// Most simultaneous leases on one Chrome process.
    #[must_use]
    pub fn contexts_per_browser(&self) -> usize {
        self.contexts_per_browser
    }

    /// Most leases the pool will ever hold at once.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.max_browsers * self.contexts_per_browser
    }
}

/// Builds [`PoolOptions`], checking the values in [`build`](Self::build).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolOptionsBuilder {
    max_browsers: usize,
    contexts_per_browser: usize,
    retire_after: usize,
    acquire_timeout: Duration,
}

impl Default for PoolOptionsBuilder {
    fn default() -> Self {
        Self {
            max_browsers: 2,
            contexts_per_browser: 4,
            retire_after: 100,
            acquire_timeout: Duration::from_secs(60),
        }
    }
}

impl PoolOptionsBuilder {
    /// Most Chrome processes at once.
    #[must_use]
    pub fn max_browsers(mut self, count: usize) -> Self {
        self.max_browsers = count;
        self
    }

    /// Most simultaneous leases on one Chrome process.
    #[must_use]
    pub fn contexts_per_browser(mut self, count: usize) -> Self {
        self.contexts_per_browser = count;
        self
    }

    /// Replaces a Chrome process once it has served this many leases.
    #[must_use]
    pub fn retire_after(mut self, leases: usize) -> Self {
        self.retire_after = leases;
        self
    }

    /// How long [`acquire`](BrowserPool::acquire) waits for a free slot.
    #[must_use]
    pub fn acquire_timeout(mut self, timeout: Duration) -> Self {
        self.acquire_timeout = timeout;
        self
    }

    /// Checks the values and builds the options.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidConfig`](crate::ErrorKind::InvalidConfig) if a count is zero or above
    /// 256, or the timeout is zero.
    pub fn build(self) -> Result<PoolOptions, SeleniumBaseError> {
        for (name, value) in [
            ("max_browsers", self.max_browsers),
            ("contexts_per_browser", self.contexts_per_browser),
            ("retire_after", self.retire_after),
        ] {
            if !(1..=256).contains(&value) {
                return Err(SeleniumBaseError::invalid_config(format!(
                    "{name} must be between 1 and 256, got {value}"
                )));
            }
        }
        if self.acquire_timeout.is_zero() {
            return Err(SeleniumBaseError::invalid_config(
                "acquire_timeout must be greater than zero".to_owned(),
            ));
        }
        Ok(PoolOptions {
            max_browsers: self.max_browsers,
            contexts_per_browser: self.contexts_per_browser,
            retire_after: self.retire_after,
            acquire_timeout: self.acquire_timeout,
        })
    }
}

/// A snapshot of a pool's activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolStats {
    /// Chrome processes currently running.
    pub browsers: usize,
    /// Leases currently held.
    pub leased: usize,
    /// Chrome processes launched over the pool's life.
    pub launched: usize,
    /// Chrome processes retired or found dead and replaced.
    pub retired: usize,
    /// Sessions in the shared store.
    pub sessions: usize,
}
