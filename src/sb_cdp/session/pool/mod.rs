//! A pool of Chrome browsers for many concurrent workers.
//!
//! [`BrowserPool::acquire`] hands a worker a [`Lease`]: an isolated
//! [`BrowserContext`] with one tab, inside one of at most `max_browsers`
//! Chrome processes. Contexts share nothing, so workers cannot see each
//! other's cookies, and releasing a lease discards its context. Chrome
//! processes are launched on demand, reused, and replaced after
//! `retire_after` leases so a long-running pool does not accumulate leaked
//! memory.
//!
//! Waiting workers queue fairly. A pool never holds more than
//! `max_browsers * contexts_per_browser` leases at once, and
//! [`acquire`](BrowserPool::acquire) gives up after `acquire_timeout`.
//!
//! The pool's [`SessionStore`] carries logins between workers, in memory only:
//! one worker signs in and calls [`Lease::save_session`]; any other calls
//! [`Lease::load_session`] and starts signed in.
//!
//! # Examples
//!
//! ```no_run
//! use seleniumbase_rs::sb_cdp::{BrowserPool, LaunchOptions, PoolOptions};
//!
//! # async fn demo() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! let pool = BrowserPool::new(
//!     LaunchOptions::builder().headless(true).build()?,
//!     PoolOptions::builder().max_browsers(2).contexts_per_browser(4).build()?,
//! );
//!
//! let worker = pool.acquire().await?;
//! worker.page().goto("https://example.com/login").await?;
//! // ... sign in ...
//! worker.save_session("alice").await?;
//! worker.release().await;
//!
//! let another = pool.acquire().await?;
//! another.page().goto("https://example.com").await?;
//! another.load_session("alice").await?; // signed in, without logging in again
//! another.release().await;
//!
//! pool.close().await;
//! # Ok(())
//! # }
//! ```

mod lease;
mod options;

pub use lease::Lease;
pub use options::{PoolOptions, PoolOptionsBuilder, PoolStats};

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use tokio::sync::{Mutex, Notify, Semaphore};
use tokio::time::Instant;

use lease::SlotLeaseGuard;

use super::browser::Browser;
use super::context::BrowserContext;
use super::context_options::ContextOptions;
use super::launch::LaunchOptions;
use super::page::Page;
use super::session_store::SessionStore;
use crate::error::SeleniumBaseError;

type LaunchFuture = Pin<Box<dyn Future<Output = Result<Browser, SeleniumBaseError>> + Send>>;
type Launcher = Arc<dyn Fn() -> LaunchFuture + Send + Sync>;

struct Slot {
    id: u64,
    browser: Browser,
    leases: usize,
    served: usize,
    /// Takes no new leases; closed once its last lease ends.
    retiring: bool,
}

#[derive(Default)]
struct State {
    slots: Vec<Slot>,
    next_id: u64,
    /// Launches currently in flight outside `self.state` so `max_browsers` is
    /// never exceeded while avoiding holding the mutex across browser startup.
    launching: usize,
}

enum CheckoutPlan {
    Reused(u64, Browser),
    Launch,
    Full,
}

struct LaunchGuard {
    shared: Arc<Shared>,
    armed: bool,
}

impl LaunchGuard {
    fn new(shared: &Arc<Shared>) -> Self {
        Self {
            shared: Arc::clone(shared),
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Ok(mut state) = self.shared.state.try_lock() {
            state.launching = state.launching.saturating_sub(1);
            drop(state);
            self.shared.freed.notify_waiters();
            return;
        }
        let shared = Arc::clone(&self.shared);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                shared.cancel_launch().await;
            });
        }
    }
}

struct Shared {
    launcher: Launcher,
    options: PoolOptions,
    permits: Arc<Semaphore>,
    state: Mutex<State>,
    freed: Notify,
    sessions: SessionStore,
    closed: AtomicBool,
    launched: AtomicUsize,
    retired: AtomicUsize,
}

fn closed_error() -> SeleniumBaseError {
    SeleniumBaseError::browser_disconnected("the browser pool is closed")
}

impl Shared {
    /// Checks out an existing browser slot or reserves a launch slot under the
    /// state mutex without holding the lock across Chrome startup.
    async fn try_take_or_reserve(&self) -> CheckoutPlan {
        let mut state = self.state.lock().await;

        // A browser that has died and has no leases left is just a leak.
        let before = state.slots.len();
        state
            .slots
            .retain(|slot| slot.leases > 0 || slot.browser.is_connected());
        self.retired
            .fetch_add(before - state.slots.len(), Ordering::Relaxed);

        let cap = self.options.contexts_per_browser;
        let retire_after = self.options.retire_after;
        if let Some(slot) = state
            .slots
            .iter_mut()
            .filter(|slot| !slot.retiring && slot.browser.is_connected() && slot.leases < cap)
            .min_by_key(|slot| slot.leases)
        {
            slot.leases += 1;
            slot.served += 1;
            slot.retiring = slot.served >= retire_after;
            return CheckoutPlan::Reused(slot.id, slot.browser.clone());
        }

        if state.slots.len() + state.launching < self.options.max_browsers {
            state.launching += 1;
            return CheckoutPlan::Launch;
        }
        CheckoutPlan::Full
    }

    async fn cancel_launch(&self) {
        let mut state = self.state.lock().await;
        state.launching = state.launching.saturating_sub(1);
        drop(state);
        self.freed.notify_waiters();
    }

    async fn commit_launched(
        &self,
        browser: Browser,
        guard: &mut LaunchGuard,
    ) -> Result<(u64, Browser), SeleniumBaseError> {
        let mut state = self.state.lock().await;
        state.launching = state.launching.saturating_sub(1);
        guard.disarm();
        if self.closed.load(Ordering::Acquire) {
            drop(state);
            if let Err(error) = browser.close().await {
                tracing::debug!(%error, "closing browser launched after pool close failed");
            }
            self.freed.notify_waiters();
            return Err(closed_error());
        }
        let retire_after = self.options.retire_after;
        self.launched.fetch_add(1, Ordering::Relaxed);
        let id = state.next_id;
        state.next_id += 1;
        state.slots.push(Slot {
            id,
            browser: browser.clone(),
            leases: 1,
            served: 1,
            retiring: retire_after <= 1,
        });
        drop(state);
        if self.options.contexts_per_browser > 1 && retire_after > 1 {
            // Other waiting tasks can immediately share the remaining contexts
            // on this freshly launched browser instead of waiting for lease 1.
            self.freed.notify_waiters();
        }
        Ok((id, browser))
    }

    /// A browser with room for one more lease, launching one if the pool is
    /// below its limit. `None` means every browser is full or already launching.
    async fn checkout(
        self: &Arc<Self>,
        deadline: Instant,
        timed_out: impl Fn() -> SeleniumBaseError,
    ) -> Result<Option<(u64, Browser)>, SeleniumBaseError> {
        match self.try_take_or_reserve().await {
            CheckoutPlan::Reused(id, browser) => Ok(Some((id, browser))),
            CheckoutPlan::Full => Ok(None),
            CheckoutPlan::Launch => {
                let mut guard = LaunchGuard::new(self);
                let browser = tokio::time::timeout_at(deadline, (self.launcher)())
                    .await
                    .ok()
                    .ok_or_else(timed_out)??;
                self.commit_launched(browser, &mut guard).await.map(Some)
            }
        }
    }

    /// Ends one lease on a slot, closing the browser if it is spent.
    async fn give_back(&self, slot_id: u64) {
        let spent = {
            let mut state = self.state.lock().await;
            let position = state.slots.iter().position(|slot| slot.id == slot_id);
            position.and_then(|position| {
                let slot = &mut state.slots[position];
                slot.leases = slot.leases.saturating_sub(1);
                let done = slot.leases == 0 && (slot.retiring || !slot.browser.is_connected());
                done.then(|| state.slots.remove(position).browser)
            })
        };
        let retired = spent.is_some();
        if let Some(browser) = spent {
            self.retired.fetch_add(1, Ordering::Relaxed);
            // The browser is being thrown away; a failure to close is moot.
            if let Err(error) = browser.close().await {
                tracing::debug!(%error, "retired pooled browser close failed");
            }
        }
        if retired {
            self.freed.notify_waiters();
        } else {
            self.freed.notify_one();
        }
    }
}

/// A pool of Chrome browsers; see the `pool` module docs.
///
/// Cloning gives another handle to the same pool.
#[derive(Clone)]
pub struct BrowserPool {
    shared: Arc<Shared>,
}

impl fmt::Debug for BrowserPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserPool")
            .field("options", &self.shared.options)
            .field("closed", &self.shared.closed.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl BrowserPool {
    /// A pool that launches Chrome with `launch`. Nothing starts until the
    /// first [`acquire`](Self::acquire).
    #[must_use]
    pub fn new(launch: LaunchOptions, options: PoolOptions) -> Self {
        Self::with_launcher(options, move || {
            let launch = launch.clone();
            async move { Browser::launch(launch).await }
        })
    }

    /// A pool that gets its browsers from `launcher`.
    ///
    /// Use it to connect to existing browsers, to launch with per-browser
    /// options, or, with the `test-util` feature, to hand out mocked browsers.
    #[must_use]
    pub fn with_launcher<F, Fut>(options: PoolOptions, launcher: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Browser, SeleniumBaseError>> + Send + 'static,
    {
        Self {
            shared: Arc::new(Shared {
                launcher: Arc::new(move || Box::pin(launcher())),
                options,
                permits: Arc::new(Semaphore::new(options.capacity())),
                state: Mutex::new(State::default()),
                freed: Notify::new(),
                sessions: SessionStore::new(),
                closed: AtomicBool::new(false),
                launched: AtomicUsize::new(0),
                retired: AtomicUsize::new(0),
            }),
        }
    }

    /// The sessions shared by every lease.
    #[must_use]
    pub fn sessions(&self) -> &SessionStore {
        &self.shared.sessions
    }

    /// Takes a free slot, waiting its turn if the pool is full.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`](crate::ErrorKind::WaitTimeout) if no slot frees up in time,
    /// [`ErrorKind::BrowserDisconnected`](crate::ErrorKind::BrowserDisconnected) if the pool is closed, and
    /// any error from launching a browser or opening its context.
    pub async fn acquire(&self) -> Result<Lease, SeleniumBaseError> {
        self.acquire_with(ContextOptions::default()).await
    }

    /// Like [`acquire`](Self::acquire), but the lease's context is set up as
    /// `context` describes. Use it to give one worker its own proxy while the
    /// others go direct.
    ///
    /// # Errors
    ///
    /// See [`acquire`](Self::acquire).
    pub async fn acquire_with(&self, context: ContextOptions) -> Result<Lease, SeleniumBaseError> {
        let shared = &self.shared;
        let timeout = shared.options.acquire_timeout;
        let deadline = Instant::now() + timeout;
        let timed_out =
            || SeleniumBaseError::wait_timeout("a free browser in the pool", Some(timeout));

        let permit = tokio::time::timeout(timeout, Arc::clone(&shared.permits).acquire_owned())
            .await
            .ok()
            .ok_or_else(timed_out)?
            .ok()
            .ok_or_else(closed_error)?;

        let (slot, browser) = loop {
            // Register notification BEFORE checking `closed` or `checkout` so a
            // concurrent `close()` or `give_back()` can never lose a wakeup.
            let notified = shared.freed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if shared.closed.load(Ordering::Acquire) {
                return Err(closed_error());
            }
            if let Some(found) = shared.checkout(deadline, timed_out).await? {
                break found;
            }
            // Every browser is full, launching, or retiring: wait for progress.
            tokio::time::timeout_at(deadline, notified)
                .await
                .ok()
                .ok_or_else(timed_out)?;
        };

        let lease_guard = SlotLeaseGuard::new(shared, slot, permit);
        let opened = open_pooled_page(&browser, context).await;
        match opened {
            Ok((context, page)) => lease_guard
                .into_lease(context, page)
                .ok_or_else(closed_error),
            Err(error) => {
                lease_guard.release_now().await;
                Err(error)
            }
        }
    }

    /// A snapshot of the pool's activity.
    pub async fn stats(&self) -> PoolStats {
        let state = self.shared.state.lock().await;
        PoolStats {
            browsers: state.slots.len(),
            leased: state.slots.iter().map(|slot| slot.leases).sum(),
            launched: self.shared.launched.load(Ordering::Relaxed),
            retired: self.shared.retired.load(Ordering::Relaxed),
            sessions: self.shared.sessions.len(),
        }
    }

    /// Closes every browser and refuses further leases. Workers waiting in
    /// [`acquire`](Self::acquire) get an error; leases already held keep
    /// working until their browser goes away.
    pub async fn close(&self) {
        self.shared.closed.store(true, Ordering::Release);
        self.shared.permits.close();
        let slots = std::mem::take(&mut self.shared.state.lock().await.slots);
        for slot in slots {
            // Shutting down; a browser that will not close is on its own.
            if let Err(error) = slot.browser.close().await {
                tracing::debug!(%error, "pooled browser close during shutdown failed");
            }
        }
        self.shared.freed.notify_waiters();
    }
}

async fn open_pooled_page(
    browser: &Browser,
    context: ContextOptions,
) -> Result<(BrowserContext, Page), SeleniumBaseError> {
    let context = browser.new_context_with(context).await?;
    match context.new_page().await {
        Ok(page) => Ok((context, page)),
        Err(error) => {
            if let Err(dispose_error) = context.dispose().await {
                tracing::debug!(
                    %dispose_error,
                    "pooled context dispose after new_page failure failed"
                );
            }
            Err(error)
        }
    }
}
