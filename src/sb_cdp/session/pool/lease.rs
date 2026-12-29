//! Isolated worker [`Lease`] handles and cancellation-safe slot guards for [`BrowserPool`].

use std::fmt;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::sync::OwnedSemaphorePermit;

#[cfg(doc)]
use super::BrowserPool;
use super::Shared;
use crate::error::SeleniumBaseError;
use crate::sb_cdp::browser::Browser;
use crate::sb_cdp::context::BrowserContext;
use crate::sb_cdp::page::Page;
use crate::sb_cdp::session_store::{Session, SessionStore};

/// Releases a checked-out browser slot and semaphore permit if context/page
/// setup fails or the calling future is cancelled before producing a [`Lease`].
pub(super) struct SlotLeaseGuard {
    shared: Arc<Shared>,
    slot: Option<u64>,
    permit: Option<OwnedSemaphorePermit>,
}

impl SlotLeaseGuard {
    pub(super) fn new(shared: &Arc<Shared>, slot: u64, permit: OwnedSemaphorePermit) -> Self {
        Self {
            shared: Arc::clone(shared),
            slot: Some(slot),
            permit: Some(permit),
        }
    }

    pub(super) fn into_lease(mut self, context: BrowserContext, page: Page) -> Option<Lease> {
        let slot = self.slot.take()?;
        let permit = self.permit.take();
        Some(Lease {
            shared: Arc::clone(&self.shared),
            slot,
            context,
            page,
            permit,
            released: false,
        })
    }

    pub(super) async fn release_now(mut self) {
        if let Some(slot) = self.slot.take() {
            self.shared.give_back(slot).await;
        }
        drop(self.permit.take());
    }
}

impl Drop for SlotLeaseGuard {
    fn drop(&mut self) {
        let Some(slot) = self.slot.take() else {
            return;
        };
        let shared = Arc::clone(&self.shared);
        let permit = self.permit.take();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                shared.give_back(slot).await;
                drop(permit);
            });
        }
    }
}

/// One worker's isolated browser context and tab, from a [`BrowserPool`].
///
/// Release it with [`release`](Self::release). Dropping it also releases it,
/// but in the background, so the slot may take a moment to free.
pub struct Lease {
    shared: Arc<Shared>,
    slot: u64,
    context: BrowserContext,
    page: Page,
    permit: Option<OwnedSemaphorePermit>,
    released: bool,
}

impl fmt::Debug for Lease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lease")
            .field("context", &self.context.to_string())
            .field("page", &self.page.to_string())
            .finish_non_exhaustive()
    }
}

impl Lease {
    /// The tab the lease opened with.
    #[must_use]
    pub fn page(&self) -> &Page {
        &self.page
    }

    /// The isolated context the lease owns.
    #[must_use]
    pub fn context(&self) -> &BrowserContext {
        &self.context
    }

    /// The Chrome process the context lives in. Other leases may be using it.
    #[must_use]
    pub fn browser(&self) -> &Browser {
        self.context.browser()
    }

    /// The pool's shared sessions.
    #[must_use]
    pub fn sessions(&self) -> &SessionStore {
        &self.shared.sessions
    }

    /// Opens another, blank tab in the lease's context.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the tab cannot be created.
    pub async fn new_page(&self) -> Result<Page, SeleniumBaseError> {
        self.context.new_page().await
    }

    /// Opens another tab in the lease's context and navigates it to `url`.
    ///
    /// # Errors
    ///
    /// As [`new_page`](Self::new_page), and [`ErrorKind::Navigation`](crate::ErrorKind::Navigation)
    /// if the page cannot be loaded.
    pub async fn new_page_at(&self, url: impl AsRef<str>) -> Result<Page, SeleniumBaseError> {
        self.context.new_page_at(url).await
    }

    /// Saves the context's cookies, and the local storage of the current
    /// page's origin, in the pool's store as `name`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser cannot be read.
    pub async fn save_session(&self, name: impl Into<String>) -> Result<(), SeleniumBaseError> {
        let mut session = Session::new(self.page.cookies().all().await?);
        let origin: String = self.page.evaluate_as("location.origin").await?;
        if origin.starts_with("http") {
            let entries = self.page.local_storage().entries().await?;
            if !entries.is_empty() {
                session = session
                    .into_builder()
                    .local_storage(origin, entries)
                    .build();
            }
        }
        self.shared.sessions.save(name, session);
        Ok(())
    }

    /// Loads the session saved as `name` into the context: its cookies, and its
    /// local storage if the current page is on the origin it was captured from.
    /// Cookies that have expired are skipped.
    ///
    /// Returns `false`, changing nothing, if there is no such session.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser refuses.
    pub async fn load_session(&self, name: &str) -> Result<bool, SeleniumBaseError> {
        let Some(session) = self.shared.sessions.load(name) else {
            return Ok(false);
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |elapsed| elapsed.as_secs_f64());
        let session = session.without_expired(now);

        self.page.cookies().set(session.cookies()).await?;
        if let Some(origin) = session.origin() {
            let here: String = self.page.evaluate_as("location.origin").await?;
            if here == origin {
                let storage = self.page.local_storage();
                for (key, value) in session.local_storage() {
                    storage.set(key, value).await?;
                }
            }
        }
        Ok(true)
    }

    /// Discards the context, with its cookies and tabs, and frees the slot.
    pub async fn release(mut self) {
        self.released = true;
        // The context is being discarded; if it is already gone, so much the better.
        if let Err(error) = self.context.dispose().await {
            tracing::debug!(%error, "pooled context dispose during release failed");
        }
        self.shared.give_back(self.slot).await;
        drop(self.permit.take());
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        let shared = Arc::clone(&self.shared);
        let context = self.context.clone();
        let slot = self.slot;
        let permit = self.permit.take();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Err(error) = context.dispose().await {
                    tracing::debug!(%error, "pooled context dispose during drop failed");
                }
                shared.give_back(slot).await;
                drop(permit);
            });
        }
    }
}
