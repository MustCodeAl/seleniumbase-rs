//! Virtual clock control via CDP `Emulation.setVirtualTimePolicy`.
//!
//! [`Page::clock`] returns a [`VirtualClock`] handle to freeze, set, resume,
//! or fast-forward browser time for deterministic timer and expiration tests.

use std::time::Duration;

use serde_json::{Value, json};

use super::core::TabCore;
use super::page::Page;
use crate::error::{ErrorKind, SeleniumBaseError};

/// Virtual time policy for `Emulation.setVirtualTimePolicy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum VirtualTimePolicy {
    /// Advance virtual time freely (or until a budget expires).
    Advance,
    /// Freeze virtual time.
    Pause,
    /// Advance virtual time only while no network fetches are pending.
    PauseIfNetworkFetchesPending,
}

impl VirtualTimePolicy {
    fn as_str(self) -> &'static str {
        match self {
            Self::Advance => "advance",
            Self::Pause => "pause",
            Self::PauseIfNetworkFetchesPending => "pauseIfNetworkFetchesPending",
        }
    }
}

/// Controls virtual browser time on a [`Page`].
#[derive(Debug, Clone)]
pub struct VirtualClock {
    tab: TabCore,
}

impl Page {
    /// Returns a [`VirtualClock`] handle to freeze, set, or fast-forward browser time.
    #[must_use]
    pub fn clock(&self) -> VirtualClock {
        VirtualClock::new(self.core().clone())
    }
}

impl VirtualClock {
    pub(crate) fn new(tab: TabCore) -> Self {
        Self { tab }
    }

    /// Installs virtual time and pauses the clock, optionally starting at `initial_time_ms`
    /// (milliseconds since the Unix epoch).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects the command.
    pub async fn install(&self, initial_time_ms: Option<i64>) -> Result<(), SeleniumBaseError> {
        self.set_policy(VirtualTimePolicy::Pause, None, initial_time_ms)
            .await
            .map(|_| ())
    }

    /// Pauses virtual time at `epoch_ms` (milliseconds since the Unix epoch).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects the command.
    pub async fn pause_at(&self, epoch_ms: i64) -> Result<(), SeleniumBaseError> {
        self.install(Some(epoch_ms)).await
    }

    /// Freezes virtual time at its current point.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects the command.
    pub async fn pause(&self) -> Result<(), SeleniumBaseError> {
        self.set_policy(VirtualTimePolicy::Pause, None, None)
            .await
            .map(|_| ())
    }

    /// Resumes virtual time so timers and `Date.now()` advance normally.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects the command.
    pub async fn resume(&self) -> Result<(), SeleniumBaseError> {
        self.set_policy(VirtualTimePolicy::Advance, None, None)
            .await
            .map(|_| ())
    }

    /// Sends `Emulation.setVirtualTimePolicy` with an optional `budget` and `initial_time_ms`.
    ///
    /// Returns `virtualTimeTicksBase` (epoch milliseconds) when reported by the browser.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects the command.
    pub async fn set_policy(
        &self,
        policy: VirtualTimePolicy,
        budget: Option<Duration>,
        initial_time_ms: Option<i64>,
    ) -> Result<Option<f64>, SeleniumBaseError> {
        let mut params = json!({ "policy": policy.as_str() });
        if let Some(duration) = budget {
            params["budget"] = Value::from(duration.as_secs_f64() * 1000.0);
        }
        if let Some(ms) = initial_time_ms {
            #[expect(
                clippy::cast_precision_loss,
                reason = "CDP initialVirtualTime is f64 seconds since epoch"
            )]
            let seconds = (ms as f64) / 1000.0;
            params["initialVirtualTime"] = Value::from(seconds);
        }
        let response = self
            .tab
            .execute("Emulation.setVirtualTimePolicy", params)
            .await?;
        Ok(response["virtualTimeTicksBase"].as_f64())
    }

    /// Fast-forwards virtual time by `duration`, waiting for `Emulation.virtualTimeBudgetExpired`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects the command
    /// or [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if the budget-expired event
    /// does not arrive within the page's default timeout.
    pub async fn fast_forward(&self, duration: Duration) -> Result<(), SeleniumBaseError> {
        if duration.is_zero() {
            return Ok(());
        }
        let mut events = self.tab.events();
        self.set_policy(VirtualTimePolicy::Advance, Some(duration), None)
            .await?;
        let wait_limit = self.tab.timeout().max(Duration::from_secs(5));
        let wait_result = tokio::time::timeout(wait_limit, async {
            while let Some(event) = events.next().await {
                if event.method == "Emulation.virtualTimeBudgetExpired" {
                    return Ok(());
                }
            }
            Err(SeleniumBaseError::from(ErrorKind::BrowserDisconnected {
                reason: "event stream closed while waiting for virtualTimeBudgetExpired".to_owned(),
            }))
        })
        .await;
        match wait_result {
            Ok(inner) => inner,
            Err(_) => Err(SeleniumBaseError::wait_timeout(
                format!("virtualTimeBudgetExpired after {duration:?}"),
                Some(wait_limit),
            )),
        }
    }

    /// Steps virtual time forward `count` times by `step` each.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) or
    /// [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if any step fails.
    pub async fn step_by(&self, step: Duration, count: u32) -> Result<(), SeleniumBaseError> {
        for _ in 0..count {
            self.fast_forward(step).await?;
        }
        Ok(())
    }

    /// Evaluates `Date.now()` in the page and returns the current epoch milliseconds.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if evaluation fails, or
    /// [`ErrorKind::Parse`](crate::ErrorKind::Parse) if the result is not a number.
    pub async fn now_ms(&self) -> Result<i64, SeleniumBaseError> {
        let value = self.tab.evaluate("Date.now()").await?;
        if let Some(ms) = value.as_i64() {
            return Ok(ms);
        }
        if let Some(ms) = value.as_f64() {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "Date.now() returns integer epoch milliseconds within i64 range"
            )]
            return Ok(ms.round() as i64);
        }
        Err(SeleniumBaseError::from(ErrorKind::Parse {
            input: value.to_string(),
            expected: "numeric Date.now() timestamp".to_owned(),
        }))
    }
}
