//! Pure value model for deferred assertions: assertions, recorded failures,
//! and the queue/report state stored on `BaseCase`.

use crate::base::selectors::Selector;
use crate::error::SeleniumBaseError;

/// A single deferred assertion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeferredAssert {
    /// Assert that the selected element exists and is visible.
    Element(Selector),
    /// Assert that the selected element exists in the page, visible or not.
    ElementPresent(Selector),
    /// Assert that the selected element contains the expected text.
    Text(String, Selector),
    /// Assert that the text of the selected element is exactly the expected text.
    ExactText(String, Selector),
    /// Assert that the selected element has visible text that is not blank.
    NonEmptyText(Selector),
}

/// A deferred assertion that did not hold.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeferredFailure {
    /// The page the assertion was evaluated on, when it could be read.
    pub url: Option<String>,
    /// Why the assertion failed.
    pub message: String,
}

impl std::fmt::Display for DeferredFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.url {
            Some(url) => write!(f, "{} (at {url})", self.message),
            None => f.write_str(&self.message),
        }
    }
}

/// Collection of deferred assertions: failures already recorded, and
/// assertions queued for [`process`](Self::process).
#[derive(Clone, Debug, Default)]
pub struct DeferredAsserts {
    pub(crate) items: Vec<DeferredAssert>,
    pub(crate) failures: Vec<DeferredFailure>,
}

impl DeferredAsserts {
    /// Queues an element-visibility assertion.
    ///
    /// It runs in [`process`](Self::process), on the page that is open then.
    /// See [`check_element`](Self::check_element) to check the current page.
    pub fn add_element(&mut self, selector: impl Into<Selector>) {
        let css: &Selector = &selector.into();
        self.items.push(DeferredAssert::Element(css.to_owned()));
    }

    /// Queues a text-content assertion.
    ///
    /// It runs in [`process`](Self::process), on the page that is open then.
    /// See [`check_text`](Self::check_text) to check the current page.
    pub fn add_text(&mut self, text: &str, selector: impl Into<Selector>) {
        let css: &Selector = &selector.into();
        self.items
            .push(DeferredAssert::Text(text.to_owned(), css.to_owned()));
    }

    /// Queues a presence assertion: `css` exists, visible or not.
    ///
    /// It runs in [`process`](Self::process), on the page that is open then.
    /// See [`check_element_present`](Self::check_element_present).
    pub fn add_element_present(&mut self, selector: impl Into<Selector>) {
        let css: &Selector = &selector.into();
        self.items
            .push(DeferredAssert::ElementPresent(css.to_owned()));
    }

    /// Queues an exact-text assertion: the text of `css` is `text`.
    ///
    /// It runs in [`process`](Self::process), on the page that is open then.
    /// See [`check_exact_text`](Self::check_exact_text).
    pub fn add_exact_text(&mut self, text: &str, selector: impl Into<Selector>) {
        let css: &Selector = &selector.into();
        self.items
            .push(DeferredAssert::ExactText(text.to_owned(), css.to_owned()));
    }

    /// Queues a non-empty-text assertion: `css` shows some text.
    ///
    /// It runs in [`process`](Self::process), on the page that is open then.
    /// See [`check_non_empty_text`](Self::check_non_empty_text).
    pub fn add_non_empty_text(&mut self, selector: impl Into<Selector>) {
        let css: &Selector = &selector.into();
        self.items
            .push(DeferredAssert::NonEmptyText(css.to_owned()));
    }

    /// Records a failure found by something other than the `check_*` methods,
    /// such as a window comparison, to be reported by [`process`](Self::process).
    pub fn record_failure(&mut self, url: Option<String>, message: impl Into<String>) {
        self.failures.push(DeferredFailure {
            url,
            message: message.into(),
        });
    }

    /// The failures recorded so far, oldest first.
    #[must_use]
    pub fn failures(&self) -> &[DeferredFailure] {
        &self.failures
    }

    /// How many assertions are queued and not yet run.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.items.len()
    }

    /// Turns accumulated failures into an error and clears them.
    pub(crate) fn report(&mut self) -> Result<(), SeleniumBaseError> {
        if self.failures.is_empty() {
            return Ok(());
        }
        let failures = std::mem::take(&mut self.failures);
        let lines: Vec<String> = failures.iter().map(ToString::to_string).collect();
        Err(SeleniumBaseError::assertion_failed(format!(
            "{} deferred assertion(s) failed:\n{}",
            failures.len(),
            lines.join("\n")
        )))
    }
}
