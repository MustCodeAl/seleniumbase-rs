// Remaining public BaseCase helpers to close the parity gap with Python SeleniumBase.
// This file is included at the end of `base_case.rs` so it shares the same scope.
//
// It also holds the two helpers every wait loop in the `base_case_impls` files
// builds on: `poll_until_true`, which polls a condition, and `http_status_code`,
// which asks a server for the status of a link.

use regex::Regex;

// -------------------------------------------------------------------------
// Internal helpers
// -------------------------------------------------------------------------

/// How often the `wait_for_*` helpers re-check their condition.
///
/// Short enough that a condition that becomes true is noticed promptly, long
/// enough that polling does not flood the driver with commands.
const WAIT_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// How many links `print_unique_links_with_status_codes` checks at once.
const LINK_CHECK_CONCURRENCY: usize = 8;

/// Time allowed for one link-status request.
const LINK_CHECK_TIMEOUT: Duration = Duration::from_secs(15);

/// Whether `error` describes the call rather than the page, so that waiting
/// longer cannot make the condition hold.
///
/// A malformed selector, an unsupported operation or a missing session fails
/// the same way on every poll, so the wait helpers report such an error at
/// once instead of polling until the timeout.
fn is_permanent_wait_error(error: &SeleniumBaseError) -> bool {
    matches!(
            error.kind(),
            ErrorKind::InvalidSelector(_)
                | ErrorKind::InvalidConfig(_)
                | ErrorKind::Unsupported(_)
                | ErrorKind::SessionNotStarted
                | ErrorKind::BrowserDisconnected { .. }
        )
}

/// What one check of a wait found.
enum Polled<T> {
    /// What the wait is for: it ends with this.
    Found(T),
    /// Not yet. `seen`, if any, says what was there instead (for example
    /// `last title: 'Home'`) and goes into the timeout message.
    Pending { seen: Option<String> },
}

/// Polls `check` until it returns `Ok(Polled::Found(value))` or `timeout_secs`
/// have passed, and returns the value.
///
/// `check` always runs at least once, even with a zero timeout. A check that
/// returns `Err` does not end the wait unless the error is permanent (see
/// [`is_permanent_wait_error`]): a page that is mid-navigation or a stale
/// element can recover. When the wait times out, the returned
/// [`ErrorKind::WaitTimeout`] carries `failure`, the time waited, what
/// the last check saw and the last error it reported, so a broken check is
/// not mistaken for a condition that never held.
async fn poll_until_found<T, F, Fut>(
    timeout_secs: u64,
    failure: String,
    mut check: F,
) -> Result<T, SeleniumBaseError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<Polled<T>, SeleniumBaseError>>,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        let (seen, last_error) = match check().await {
            Ok(Polled::Found(value)) => return Ok(value),
            Ok(Polled::Pending { seen }) => (seen, None),
            Err(error) if is_permanent_wait_error(&error) => return Err(error),
            Err(error) => (None, Some(error)),
        };
        let now = tokio::time::Instant::now();
        if now >= deadline {
            let seen = seen.map(|seen| format!(" ({seen})")).unwrap_or_default();
            let error = last_error
                .map(|error| format!(" (last error: {error})"))
                .unwrap_or_default();
            return Err(SeleniumBaseError::wait_timeout(format!(
                "{failure} after {timeout_secs}s{seen}{error}"
            ), None));
        }
        tokio::time::sleep(WAIT_POLL_INTERVAL.min(deadline - now)).await;
    }
}

/// What a poll for the text of an element ended with.
struct ShownText {
    /// Whether the text held when the poll ended.
    held: bool,
    /// The text of the element, or `None` if no element was found or it was
    /// not displayed.
    seen: Option<String>,
}

/// `Found` with the first of `elements`, or `Pending` if there is none.
fn first_found(elements: Vec<Element>) -> Polled<Element> {
    elements
        .into_iter()
        .next()
        .map_or(Polled::Pending { seen: None }, Polled::Found)
}

/// Polls `check` until it returns `Ok(true)` or `timeout_secs` have passed.
///
/// A [`poll_until_found`] for a condition that has no value to hand back; see
/// there for how errors and the timeout are handled.
async fn poll_until_true<F, Fut>(
    timeout_secs: u64,
    failure: String,
    mut check: F,
) -> Result<(), SeleniumBaseError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<bool, SeleniumBaseError>>,
{
    poll_until_found(timeout_secs, failure, || {
        let pending = check();
        async move {
            Ok(if pending.await? {
                Polled::Found(())
            } else {
                Polled::Pending { seen: None }
            })
        }
    })
    .await
}

/// The client every link check shares: it does not follow redirects, because
/// the status of the link itself is the answer, and gives up after
/// [`LINK_CHECK_TIMEOUT`].
fn link_check_client() -> Result<&'static reqwest::Client, SeleniumBaseError> {
    static CLIENT: std::sync::OnceLock<Result<reqwest::Client, String>> =
        std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            crate::install_tls_provider();
            reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(LINK_CHECK_TIMEOUT)
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|reason| SeleniumBaseError::invalid_config(reason.clone()))
}

/// HTTP status code `url` answers with.
///
/// Redirects are not followed, so a moved page reports `301` or `302` rather
/// than the status of wherever it points; that matches Python SeleniumBase's
/// `link_status_code`. The check is a `HEAD` request, repeated as a `GET`
/// when the server does not implement `HEAD` (405 or 501).
///
/// # Errors
///
/// Returns [`ErrorKind::Network`] when the request cannot be made or
/// gets no answer, for example for a refused connection or a URL that is not
/// HTTP(S).
async fn http_status_code(url: &str) -> Result<u16, SeleniumBaseError> {
    let client = link_check_client()?;
    let failed = |e: reqwest::Error| SeleniumBaseError::network(url, 0, e.to_string());
    let status = client.head(url).send().await.map_err(failed)?.status();
    if matches!(status.as_u16(), 405 | 501) {
        return Ok(client.get(url).send().await.map_err(failed)?.status().as_u16());
    }
    Ok(status.as_u16())
}

/// Status codes of `links`, checked [`LINK_CHECK_CONCURRENCY`] at a time and
/// returned in the order given.
async fn check_links(links: Vec<String>) -> Vec<(String, Result<u16, SeleniumBaseError>)> {
    use futures_util::stream::{self, StreamExt};
    stream::iter(links)
        .map(|link| async move {
            let status = http_status_code(&link).await;
            (link, status)
        })
        .buffered(LINK_CHECK_CONCURRENCY)
        .collect()
        .await
}

fn regex_or_err(pattern: &str) -> Result<Regex, SeleniumBaseError> {
    Regex::new(pattern).map_err(|e| SeleniumBaseError::invalid_config(e.to_string()))
}

impl BaseCase {
    // =====================================================================
    // Generic / assertion helpers
    // =====================================================================

    /// Fails the test immediately with `message`.
    ///
    /// # Errors
    ///
    /// Always returns [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed) containing
    /// `message`.
    pub fn fail(&self, message: &str) -> Result<(), SeleniumBaseError> {
        Err(SeleniumBaseError::assertion_failed(message.to_owned()))
    }

    /// Pauses for `seconds`, whole or fractional (`wait(2)`, `wait(0.5)`). The
    /// same as [`sleep`](Self::sleep), as in Python, where `wait` is its alias:
    /// the pause is cut short by nothing, and it is recorded where the run
    /// settings record sleeps.
    pub async fn wait(&self, seconds: impl Into<f64>) {
        self.sleep(seconds.into()).await;
    }

    /// Changes how long actions wait for their element by default, up or down,
    /// for the rest of the test or until
    /// [`reset_default_timeout`](Self::reset_default_timeout).
    ///
    /// Corresponds to Python's `set_default_timeout`, which allows 0.5 to 60
    /// seconds; whole seconds here, so `seconds` is held to 1 to 60. Waits that
    /// are given a timeout of their own keep it. This is the same default
    /// [`set_timeout`](Self::set_timeout) changes, and it is not the test's
    /// overall limit (see [`set_time_limit`](Self::set_time_limit)).
    pub fn set_default_timeout(&mut self, seconds: u64) {
        self.default_timeout_before.get_or_insert(self.timeout_secs);
        self.timeout_secs = seconds.clamp(1, 60);
    }

    /// Puts back the default timeout that
    /// [`set_default_timeout`](Self::set_default_timeout) replaced. Does nothing
    /// if it was never called.
    pub fn reset_default_timeout(&mut self) {
        if let Some(original) = self.default_timeout_before.take() {
            self.timeout_secs = original;
        }
    }

    /// Alias for `property`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`property`](Self::property).
    pub async fn property_value(&mut self, selector: impl Into<Selector>, property: &str,) -> Result<Option<String>, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.property(css, property).await
    }

    /// Asserts that `css` is in the DOM, visible or not, waiting up to the
    /// default timeout ([`set_timeout`](Self::set_timeout)) for it, as
    /// Python's `assert_element_present` does.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the element is not
    /// there when the timeout ends.
    pub async fn assert_element_present(&self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.check_time_limit()?;
        let timeout = self.default_wait_secs();
        poll_until_true(timeout, String::new(), || self.is_element_present(css))
            .await
            .map_err(|error| match error.kind() { ErrorKind::WaitTimeout(_) => SeleniumBaseError::assertion_failed(format!(
                "Element '{css}' was not present after {timeout}s"
            )), _ => error, })
    }

    /// Asserts that every selector in `selectors` is displayed, waiting for
    /// each up to the default timeout, as Python's `assert_elements` does.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed) if any selector is
    /// not displayed before the timeout, or the underlying lookup error if a selector is invalid
    /// or the session fails.
    pub async fn assert_elements(&self, selectors: &[&str]) -> Result<(), SeleniumBaseError> {
        for css in selectors {
            self.assert_element(*css).await?;
        }
        Ok(())
    }

    /// Asserts that every selector in `selectors` is visible.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed) if any selector is
    /// not visible before the timeout, or the underlying lookup error if a selector is invalid or
    /// the session fails.
    pub async fn assert_elements_visible(
        &mut self,
        selectors: &[&str],
    ) -> Result<(), SeleniumBaseError> {
        for css in selectors {
            self.assert_element_visible(*css).await?;
        }
        Ok(())
    }

    /// Asserts that at least one selector in `selectors` is present.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when none is present, and
    /// the error itself when a selector is invalid or the lookup fails, rather
    /// than counting it as "not present".
    pub async fn assert_any_of_elements_present(
        &self,
        selectors: &[&str],
    ) -> Result<(), SeleniumBaseError> {
        for css in selectors {
            if self.is_element_present(*css).await? {
                return Ok(());
            }
        }
        Err(SeleniumBaseError::assertion_failed(format!(
            "None of the selectors were present: {}",
            selectors.join(", ")
        )))
    }

    /// Asserts that `text` is not the visible text of `css`, giving the text
    /// up to the default timeout to go away. The text comes first and the
    /// selector second, as in Python's
    /// `assert_exact_text_not_visible(text, selector)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the text is still the
    /// text of the element when the timeout ends.
    pub async fn assert_exact_text_not_visible(&self,
    text: &str, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.check_time_limit()?;
        poll_until_true(
            self.default_wait_secs(),
            String::new(),
            || async { Ok(!self.is_exact_text_visible(text, css).await?) },
        )
        .await
        .map_err(|error| match error.kind() { ErrorKind::WaitTimeout(_) => SeleniumBaseError::assertion_failed(format!(
            "Exact text '{text}' was unexpectedly visible in '{css}'"
        )), _ => error, })
    }

    /// Asserts that `css` has non-empty visible text.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`](crate::ErrorKind::AssertionFailed) if the element has
    /// no non-empty visible text, or [`ErrorKind::InvalidSelector`](crate::ErrorKind::InvalidSelector)
    /// / [`ErrorKind::WebDriver`](crate::ErrorKind::WebDriver) /
    /// [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if querying the element fails.
    pub async fn assert_non_empty_text(&self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        if !self.is_non_empty_text_visible(css).await? {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Element '{}' did not have non-empty visible text",
                css
            )));
        }
        let message = demo::non_empty_text_message(css);
        self.demo_assert_success(&message, Some(css)).await;
        Ok(())
    }

    // =====================================================================
    // Wait helpers
    //
    // Each helper polls through `poll_until_true`: a check that fails with an
    // error is retried until the timeout (permanent errors such as an invalid
    // selector are returned at once), and the timeout error names the last
    // failure.
    // =====================================================================

    /// Waits up to `timeout_secs` for `css` to leave the DOM.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element is still
    /// present after the timeout.
    pub async fn wait_for_element_not_present(&self, selector: impl Into<Selector>, timeout_secs: u64,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        poll_until_true(
            self.effective_timeout(timeout_secs),
            format!("Element '{css}' was still present"),
            || async { Ok(!self.is_element_present(css).await?) },
        )
        .await
    }

    /// Waits up to `timeout_secs` for the element at `selector` to be displayed with
    /// exactly `text` as its text. The text comes first and the selector
    /// second, as in Python's `wait_for_exact_text_visible(text, selector)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the text is not visible
    /// after the timeout.
    pub async fn wait_for_exact_text_visible(&self,
    text: &str, selector: impl Into<Selector>, timeout_secs: u64,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        poll_until_true(
            self.effective_timeout(timeout_secs),
            format!("Exact text '{text}' was not visible in '{css}'"),
            || self.is_exact_text_visible(text, css),
        )
        .await
    }

    /// Waits up to `timeout_secs` for exact `text` to not be the visible text
    /// of `css`. The text comes first and the selector second, as in Python's
    /// `wait_for_exact_text_not_visible(text, selector)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the text is still visible
    /// after the timeout.
    pub async fn wait_for_exact_text_not_visible(&self,
    text: &str, selector: impl Into<Selector>, timeout_secs: u64,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        poll_until_true(
            self.effective_timeout(timeout_secs),
            format!("Exact text '{text}' was still visible in '{css}'"),
            || async { Ok(!self.is_exact_text_visible(text, css).await?) },
        )
        .await
    }

    /// Waits up to `timeout_secs` for `css` to contain non-empty visible text.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element has no visible
    /// text after the timeout.
    pub async fn wait_for_non_empty_text(&self, selector: impl Into<Selector>, timeout_secs: u64,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        poll_until_true(
            self.effective_timeout(timeout_secs),
            format!("Non-empty text was not visible in '{css}'"),
            || self.is_non_empty_text_visible(css),
        )
        .await
    }

    /// Alias for `wait_for_non_empty_text`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`wait_for_non_empty_text`](Self::wait_for_non_empty_text).
    pub async fn wait_for_non_empty_text_visible(&self, selector: impl Into<Selector>, timeout_secs: u64,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.wait_for_non_empty_text(css, timeout_secs).await
    }

    /// Waits up to `timeout_secs` for the element at `selector` to be displayed and
    /// contain `text`. Pass `"body"` for the text anywhere on the page. The
    /// text comes first and the selector second, as in Python's
    /// `wait_for_text_visible(text, selector)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the text is not visible
    /// after the timeout.
    pub async fn wait_for_text_visible(&self,
    text: &str, selector: impl Into<Selector>, timeout_secs: u64,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        poll_until_true(
            self.effective_timeout(timeout_secs),
            format!("Text '{text}' was not visible in '{css}'"),
            || self.is_text_visible(text, css),
        )
        .await
    }

    /// Waits up to `timeout_secs` for `text` to not be visible in the element at
    /// `selector` (also when the element is gone). The text comes first and the
    /// selector second, as in Python's `wait_for_text_not_visible(text,
    /// selector)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the text is still visible
    /// after the timeout.
    pub async fn wait_for_text_not_visible(&self,
    text: &str, selector: impl Into<Selector>, timeout_secs: u64,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        poll_until_true(
            self.effective_timeout(timeout_secs),
            format!("Text '{text}' was still visible in '{css}'"),
            || async { Ok(!self.is_text_visible(text, css).await?) },
        )
        .await
    }
}

#[cfg(test)]
mod tests_common {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Serves `respond(method, path) -> (status, location)` on a loopback port.
    fn serve(respond: fn(&str, &str) -> (u16, Option<&'static str>)) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        let address = listener.local_addr().expect("bound address");
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buffer = [0_u8; 2048];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let mut parts = request.lines().next().unwrap_or("").split(' ');
                let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
                let (status, location) = respond(method, path);
                let location = location.map_or_else(String::new, |l| format!("Location: {l}\r\n"));
                let response = format!(
                    "HTTP/1.1 {status} X\r\n{location}Content-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{address}")
    }

    #[tokio::test(start_paused = true)]
    async fn poll_returns_as_soon_as_the_condition_holds() {
        let calls = AtomicUsize::new(0);
        let result = poll_until_true(10, "never".to_owned(), || async {
            Ok(calls.fetch_add(1, Ordering::SeqCst) == 2)
        })
        .await;
        assert!(result.is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn poll_checks_once_even_with_a_zero_timeout() {
        let calls = AtomicUsize::new(0);
        let result = poll_until_true(0, "gone".to_owned(), || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(false)
        })
        .await;
        assert!(matches!(result.as_ref().map_err(SeleniumBaseError::kind), Err(ErrorKind::WaitTimeout (m)) if m == "gone after 0s") );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn poll_timeout_names_the_last_error_instead_of_hiding_it() {
        let result = poll_until_true(1, "Element 'x' was not visible".to_owned(), || async {
            Err(SeleniumBaseError::from(ErrorKind::StaleElement { selector: "x".to_owned(), }))
        })
        .await;
        let Err(ErrorKind::WaitTimeout(message)) = result.as_ref().map_err(SeleniumBaseError::kind) else { panic!("expected a timeout, got {result:?}"); };
        assert!(message.contains("Element 'x' was not visible after 1s"), "{message}");
        assert!(message.contains("stale element reference"), "{message}");
    }

    #[tokio::test(start_paused = true)]
    async fn poll_recovers_from_a_transient_error() {
        let calls = AtomicUsize::new(0);
        let result = poll_until_true(5, "never".to_owned(), || async {
            match calls.fetch_add(1, Ordering::SeqCst) {
                0 => Err(SeleniumBaseError::from(ErrorKind::StaleElement { selector: "x".to_owned(), })),
                _ => Ok(true),
            }
        })
        .await;
        assert!(result.is_ok(), "{result:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn poll_returns_a_permanent_error_without_waiting_for_the_timeout() {
        let calls = AtomicUsize::new(0);
        let result = poll_until_true(3600, "never".to_owned(), || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Err(SeleniumBaseError::invalid_selector("(".to_owned()))
        })
        .await;
        assert!(matches!(result.as_ref().map_err(SeleniumBaseError::kind), Err(ErrorKind::InvalidSelector (_)) ) , "{result:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "a permanent error must not be retried");
    }

    #[tokio::test(start_paused = true)]
    async fn poll_never_sleeps_past_the_deadline() {
        let started = tokio::time::Instant::now();
        let _ = poll_until_true(1, "slow".to_owned(), || async { Ok(false) }).await;
        assert_eq!(started.elapsed(), Duration::from_secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn poll_until_found_hands_back_what_it_found() {
        let calls = AtomicUsize::new(0);
        let found = poll_until_found(10, "never".to_owned(), || async {
            Ok(match calls.fetch_add(1, Ordering::SeqCst) {
                0 | 1 => Polled::Pending { seen: None },
                n => Polled::Found(n * 10),
            })
        })
        .await;
        assert_eq!(found.unwrap(), 20);
    }

    #[tokio::test(start_paused = true)]
    async fn poll_timeout_names_what_the_last_check_saw() {
        let calls = AtomicUsize::new(0);
        let result: Result<(), _> = poll_until_found(1, "Title did not contain 'B'".to_owned(), || async {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            Ok(Polled::Pending {
                seen: Some(format!("last title: 'A{n}'")),
            })
        })
        .await;
        let Err(ErrorKind::WaitTimeout(message)) = result.as_ref().map_err(SeleniumBaseError::kind) else { panic!("expected a timeout, got {result:?}"); };
        assert!(message.starts_with("Title did not contain 'B' after 1s ("), "{message}");
        // The check that ran last is the one named, not the first.
        let runs = calls.load(Ordering::SeqCst);
        assert!(runs > 1);
        assert!(message.contains(&format!("last title: 'A{}'", runs - 1)), "{message}");
    }

    #[tokio::test]
    async fn status_code_is_the_first_response_not_the_end_of_a_redirect() {
        let base = serve(|_, path| match path {
            "/moved" => (302, Some("/ok")),
            "/gone" => (404, None),
            _ => (200, None),
        });
        assert_eq!(http_status_code(&format!("{base}/moved")).await.unwrap(), 302);
        assert_eq!(http_status_code(&format!("{base}/gone")).await.unwrap(), 404);
        assert_eq!(http_status_code(&format!("{base}/ok")).await.unwrap(), 200);
    }

    #[tokio::test]
    async fn status_code_asks_again_with_get_when_head_is_not_allowed() {
        let base = serve(|method, _| if method == "HEAD" { (405, None) } else { (200, None) });
        assert_eq!(http_status_code(&format!("{base}/page")).await.unwrap(), 200);
    }

    #[tokio::test]
    async fn status_code_reports_a_failed_request_as_an_error() {
        // Nothing listens on a port that was just released.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let refused = http_status_code(&format!("http://127.0.0.1:{port}/")).await;
        assert!(matches!(refused.as_ref().map_err(SeleniumBaseError::kind), Err(ErrorKind::Network { .. }) ) , "{refused:?}");
        let not_http = http_status_code("javascript:void(0)").await;
        assert!(matches!(not_http.as_ref().map_err(SeleniumBaseError::kind), Err(ErrorKind::Network { .. }) ) , "{not_http:?}");
    }

    #[tokio::test]
    async fn check_links_keeps_the_order_it_was_given() {
        let base = serve(|_, path| match path {
            "/a" => (200, None),
            "/b" => (404, None),
            _ => (500, None),
        });
        let links: Vec<String> = ["/c", "/a", "/b"].iter().map(|p| format!("{base}{p}")).collect();
        let checked = check_links(links.clone()).await;
        let codes: Vec<u16> = checked.iter().map(|(_, r)| *r.as_ref().unwrap()).collect();
        assert_eq!(codes, [500, 200, 404]);
        assert_eq!(checked.iter().map(|(l, _)| l.clone()).collect::<Vec<_>>(), links);
    }
}

/// Helpers for the tests that need a real Chrome (marked `#[ignore]`).
///
/// Run them with `cargo test --lib -- --ignored`. They launch a headless
/// Chrome through the Pure CDP engine and serve pages from a loopback port, so
/// they need no WebDriver and no network.
#[cfg(test)]
pub(crate) mod chrome_support {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use crate::sb_cdp::{Browser, LaunchOptions, Page};

    /// Serves `(path, status, extra headers, body)` routes on a loopback port
    /// and returns its `http://host:port` base. An unknown path answers 404.
    pub fn serve(routes: Vec<(&'static str, u16, String, String)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        let address = listener.local_addr().expect("bound address");
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buffer = [0_u8; 4096];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let path = request
                    .lines()
                    .next()
                    .and_then(|line| line.split(' ').nth(1))
                    .unwrap_or("/");
                let (status, headers, body) = routes
                    .iter()
                    .find(|route| route.0 == path)
                    .map_or((404, String::new(), String::new()), |route| {
                        (route.1, route.2.clone(), route.3.clone())
                    });
                let response = format!(
                    "HTTP/1.1 {status} X\r\n{headers}Content-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{address}")
    }

    /// Launches a headless Chrome and opens `url` in its first tab.
    pub async fn open(url: &str) -> (Browser, Page) {
        let options = LaunchOptions::builder()
            .headless(true)
            .no_sandbox(std::env::var_os("CI").is_some())
            .window_size(1000, 800)
            .build()
            .expect("launch options");
        let browser = Browser::launch(options).await.expect("Chrome starts");
        let page = browser.default_page().await.expect("a first tab");
        page.goto(url).await.expect("the page loads");
        (browser, page)
    }

    /// Serves `html` at `/` and opens it.
    pub async fn open_html(html: &str) -> (Browser, Page) {
        let base = serve(vec![("/", 200, String::new(), html.to_owned())]);
        open(&format!("{base}/")).await
    }
}

/// A minimal W3C WebDriver server on a loopback port, for the tests that need
/// a [`BaseCase`] with a WebDriver session but no browser.
///
/// The server answers the new-session, timeouts and delete-session commands
/// itself and passes every other command to the closure given to
/// [`MockWebDriver::start`], which sees the method, the path (relative to the
/// session: `/element`, not `/session/mock/element`) and the JSON body. Every
/// request is recorded, so a test can say what was sent.
#[cfg(test)]
pub(crate) mod webdriver_support {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};

    use serde_json::{json, Value};

    use super::{BaseCase, BrowserConfig};

    /// The key W3C WebDriver gives an element reference.
    const ELEMENT_KEY: &str = "element-6066-11e4-a52e-4f735466cecf";

    /// An element reference for the element with `id`.
    pub fn element(id: &str) -> Value {
        json!({ ELEMENT_KEY: id })
    }

    /// What the server answers a command with.
    pub enum Reply {
        /// The command succeeded and returned this `value`.
        Value(Value),
        /// The command failed: the HTTP status and the W3C error code.
        Error(u16, &'static str),
    }

    /// A request the server received.
    #[derive(Clone, Debug)]
    pub struct Seen {
        pub method: String,
        /// Relative to the session: `/title`, not `/session/mock/title`.
        pub path: String,
        pub body: Value,
    }

    /// The running server.
    pub struct MockWebDriver {
        url: String,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    impl MockWebDriver {
        /// Starts the server. `capabilities` is what a new session reports.
        pub fn start(
            capabilities: Value,
            respond: impl Fn(&Seen) -> Reply + Send + Sync + 'static,
        ) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
            let address = listener.local_addr().expect("bound address");
            let seen = Arc::new(Mutex::new(Vec::new()));
            let respond: Arc<dyn Fn(&Seen) -> Reply + Send + Sync> = Arc::new(respond);
            let log = Arc::clone(&seen);
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    let (log, respond, capabilities) =
                        (Arc::clone(&log), Arc::clone(&respond), capabilities.clone());
                    std::thread::spawn(move || answer(stream, &log, &*respond, &capabilities));
                }
            });
            Self {
                url: format!("http://{address}"),
                seen,
            }
        }

        /// The address of the server, for a [`BrowserConfig`] that is not made
        /// by [`base_case`](Self::base_case).
        pub fn url(&self) -> &str {
            &self.url
        }

        /// The requests received for `path` so far, oldest first.
        pub fn requests(&self, path: &str) -> Vec<Seen> {
            self.seen
                .lock()
                .expect("request log")
                .iter()
                .filter(|request| request.path == path)
                .cloned()
                .collect()
        }

        /// Every request received so far, oldest first, so a test can check
        /// the order in which commands were sent.
        pub fn all_requests(&self) -> Vec<Seen> {
            self.seen.lock().expect("request log").clone()
        }

        /// A [`BaseCase`] whose session is on this server.
        pub async fn base_case(&self) -> BaseCase {
            let mut config = BrowserConfig::builder().webdriver_url(self.url.clone()).build().expect("a valid config");
            config.session.auto_start_driver = false;
            BaseCase::new(config)
                .await
                .expect("the mock WebDriver accepts a session")
        }
    }

    /// Reads one request, answers it, and closes the connection.
    fn answer(
        mut stream: TcpStream,
        seen: &Mutex<Vec<Seen>>,
        respond: &(dyn Fn(&Seen) -> Reply + Send + Sync),
        capabilities: &Value,
    ) {
        let Some((method, target, body)) = read_request(&mut stream) else {
            return;
        };
        let path = target
            .strip_prefix("/session/mock")
            .unwrap_or(&target)
            .to_owned();
        let request = Seen { method, path, body };
        let reply = match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/session") => {
                Reply::Value(json!({ "sessionId": "mock", "capabilities": capabilities }))
            }
            ("POST", "/timeouts") | ("DELETE", "") => Reply::Value(Value::Null),
            _ => respond(&request),
        };
        seen.lock().expect("request log").push(request);
        let (status, value) = match reply {
            Reply::Value(value) => (200, value),
            Reply::Error(status, code) => (
                status,
                json!({ "error": code, "message": code, "stacktrace": "" }),
            ),
        };
        let body = json!({ "value": value }).to_string();
        let response = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: application/json; charset=utf-8\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
    }

    /// The method, target and JSON body of the request on `stream`.
    fn read_request(stream: &mut TcpStream) -> Option<(String, String, Value)> {
        let mut buffer = Vec::new();
        let mut chunk = [0_u8; 4096];
        let header_end = loop {
            if let Some(at) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                break at + 4;
            }
            let read = stream.read(&mut chunk).ok().filter(|read| *read > 0)?;
            buffer.extend_from_slice(&chunk[..read]);
        };
        let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
        let mut request_line = head.lines().next()?.split(' ');
        let method = request_line.next()?.to_owned();
        let target = request_line.next()?.to_owned();
        let length = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or(0);
        while buffer.len() < header_end + length {
            let read = stream.read(&mut chunk).ok().filter(|read| *read > 0)?;
            buffer.extend_from_slice(&chunk[..read]);
        }
        let body =
            serde_json::from_slice(&buffer[header_end..header_end + length]).unwrap_or(Value::Null);
        Some((method, target, body))
    }
}

/// Tests of `BaseCase` commands against a mock WebDriver (see
/// [`webdriver_support`]).
#[cfg(test)]
mod tests_with_a_driver {
    use super::webdriver_support::{element, MockWebDriver, Reply, Seen};
    use super::*;
    use serde_json::json;

    fn method_and_path(request: &Seen) -> (&str, &str) {
        (request.method.as_str(), request.path.as_str())
    }

    #[tokio::test]
    async fn an_element_that_is_there_is_found_even_with_a_zero_timeout() {
        let driver = MockWebDriver::start(json!({}), |request| match method_and_path(request) {
            ("POST", "/element") => Reply::Value(element("e1")),
            ("POST", "/elements") => Reply::Value(json!([element("e1")])),
            _ => Reply::Value(Value::Null),
        });
        let sb = driver.base_case().await;
        sb.wait_for_element_present("#a", 0)
            .await
            .expect("a wait checks at least once");
    }

    #[tokio::test]
    async fn a_wait_for_an_element_that_is_not_there_times_out() {
        let driver = MockWebDriver::start(json!({}), |request| match method_and_path(request) {
            ("POST", "/element") => Reply::Error(404, "no such element"),
            _ => Reply::Value(Value::Null),
        });
        let sb = driver.base_case().await;
        let error = sb
            .wait_for_element_present("#a", 0)
            .await
            .expect_err("nothing matches");
        assert!(matches!(error.kind(), ErrorKind::WaitTimeout(_)), "{error:?}");
    }

    #[tokio::test]
    async fn the_driver_is_told_which_kind_of_selector_was_given() {
        let driver = MockWebDriver::start(json!({}), |request| match method_and_path(request) {
            ("POST", "/element") => Reply::Value(element("e1")),
            _ => Reply::Value(Value::Null),
        });
        let sb = driver.base_case().await;
        for selector in ["#a", "//div[@id='b']", "link=Home", "p_link=Hom"] {
            sb.wait_for_element_present(selector, 1).await.unwrap();
        }

        let lookups: Vec<(String, String)> = driver
            .requests("/element")
            .iter()
            .map(|request| {
                let text = |key: &str| request.body[key].as_str().unwrap_or_default().to_owned();
                (text("using"), text("value"))
            })
            .collect();
        let expected = [
            ("css selector", "#a"),
            ("xpath", "//div[@id='b']"),
            ("link text", "Home"),
            ("partial link text", "Hom"),
        ];
        assert_eq!(lookups.len(), expected.len(), "{lookups:?}");
        for (lookup, (using, value)) in lookups.iter().zip(expected) {
            assert_eq!((lookup.0.as_str(), lookup.1.as_str()), (using, value));
        }
    }

    #[tokio::test]
    async fn the_cookie_string_comes_from_the_driver() {
        let driver = MockWebDriver::start(json!({}), |request| match method_and_path(request) {
            ("GET", "/cookie") => Reply::Value(json!([
                { "name": "sid", "value": "abc", "path": "/", "domain": "localhost",
                  "secure": false, "httpOnly": true },
                { "name": "theme", "value": "dark", "path": "/", "domain": "localhost",
                  "secure": false, "httpOnly": false },
            ])),
            _ => Reply::Value(Value::Null),
        });
        let sb = driver.base_case().await;
        assert_eq!(sb.cookie_string().await.unwrap(), "sid=abc; theme=dark");
    }

    #[tokio::test]
    async fn the_driver_version_is_the_one_the_session_reports() {
        let driver = MockWebDriver::start(
            json!({
                "browserName": "chrome",
                "chrome": { "chromedriverVersion": "152.0.7977.64 (506c834e-refs/branch-heads/7977@{#1891})" },
            }),
            |_| Reply::Value(Value::Null),
        );
        let sb = driver.base_case().await;
        assert_eq!(sb.chromedriver_version().unwrap(), "152.0.7977.64");
        assert_eq!(sb.chromium_driver_version().unwrap(), "152.0.7977.64");

        let firefox = MockWebDriver::start(json!({ "browserName": "firefox" }), |_| {
            Reply::Value(Value::Null)
        });
        let sb = firefox.base_case().await;
        assert!(matches!(sb.chromedriver_version().map_err(SeleniumBaseError::into_kind), Err(ErrorKind::Unsupported(_)) ));
    }

    #[tokio::test]
    async fn only_severe_entries_of_the_browser_log_are_js_errors() {
        let log = |entries: Value| {
            MockWebDriver::start(json!({}), move |request| match method_and_path(request) {
                ("POST", "/log") => Reply::Value(entries.clone()),
                ("GET", "/url") => Reply::Value(json!("http://localhost:8080/page")),
                _ => Reply::Value(Value::Null),
            })
        };
        let quiet = log(json!([
            { "level": "INFO", "message": "0 errors found", "timestamp": 1 },
            { "level": "WARNING", "message": "error-prone but a warning", "timestamp": 2 },
        ]));
        quiet
            .base_case()
            .await
            .assert_no_js_errors()
            .await
            .expect("no severe entries");

        let broken = log(json!([
            { "level": "SEVERE", "message": "http://localhost:8080/app.js 1:1 Uncaught TypeError: x", "timestamp": 3 },
        ]));
        let error = broken
            .base_case()
            .await
            .assert_no_js_errors()
            .await
            .unwrap_err();
        let ErrorKind::AssertionFailed(message) = error.kind() else { panic!("expected an assertion failure, got {error:?}"); };
        assert!(
            message.contains("Uncaught TypeError") && message.contains("localhost:8080/page"),
            "{message}"
        );
    }

    #[tokio::test]
    async fn the_domain_url_is_a_pure_function_of_its_argument() {
        let sb = BaseCase::without_session(crate::browser::config::BrowserConfig::default());
        for (url, domain) in [
            ("http://localhost:8080/a/b?c=d#e", "http://localhost:8080"),
            (
                "https://blog.xkcd.com/2014/07/22/what-if-book-tour/",
                "https://blog.xkcd.com",
            ),
            ("https://example.com", "https://example.com"),
            // The scheme's own port is not kept.
            ("https://example.com:443/x", "https://example.com"),
            // Python hands back what is not an http(s) URL as it is.
            ("about:blank", "about:blank"),
            ("file:///tmp/a.html", "file:///tmp/a.html"),
        ] {
            assert_eq!(sb.domain_url(url).unwrap(), domain, "{url}");
        }
    }
}

/// `BaseCase::devtools_endpoint` against a mock WebDriver whose reported
/// `debuggerAddress` is a loopback thread that plays Chrome's `/json/version`.
#[cfg(test)]
mod devtools_endpoint_tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use serde_json::{json, Value};

    use super::webdriver_support::{MockWebDriver, Reply};
    use super::*;

    /// Answers every request on a loopback port with `version` and returns
    /// the `host:port` that Chrome would report as its `debuggerAddress`.
    fn serve_version(version: &Value) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        let address = listener.local_addr().expect("bound address");
        let body = version.to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut request = [0_u8; 4096];
                let _ = stream.read(&mut request);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        address.to_string()
    }

    /// A case on a mock driver that reports `capabilities` for its session.
    async fn case_reporting(capabilities: Value) -> (MockWebDriver, BaseCase) {
        let driver = MockWebDriver::start(capabilities, |_| Reply::Value(Value::Null));
        let sb = driver.base_case().await;
        (driver, sb)
    }

    #[tokio::test]
    async fn a_chromium_session_names_the_endpoint_its_driver_reported() {
            let advertised = "ws://127.0.0.1:9/devtools/browser/0a1b";
            let address = serve_version(&json!({ "webSocketDebuggerUrl": advertised }));
            let (_driver, sb) = case_reporting(json!({
                "browserName": "chrome",
                "goog:chromeOptions": { "debuggerAddress": address },
            }))
            .await;
    
            let endpoint = sb.devtools_endpoint().await.expect("the endpoint answers");
    
            // The WebSocket address is the browser's own: it is passed on, not dialled.
            assert_eq!(endpoint.http_url(), format!("http://{address}"));
            assert_eq!(endpoint.websocket_url(), advertised);
        }
    
        #[tokio::test]
        async fn a_session_whose_driver_reports_no_address_is_unsupported() {
            let (_driver, sb) = case_reporting(json!({ "browserName": "firefox" })).await;
    
            let error = sb.devtools_endpoint().await.expect_err("no DevTools address");
    
            assert!(matches!(error.kind(), ErrorKind::Unsupported(_)), "{error:?}");
        }
    
        #[tokio::test]
        async fn a_browser_that_advertises_no_websocket_is_a_cdp_driver_error() {
            let address = serve_version(&json!({ "Browser": "Chrome/150.0.0.0" }));
            let (_driver, sb) = case_reporting(json!({
                "goog:chromeOptions": { "debuggerAddress": address },
            }))
            .await;
    
            let error = sb.devtools_endpoint().await.expect_err("no WebSocket");
    
            let ErrorKind::CdpDriver(reason) = error.kind() else { panic!("expected a CdpDriver error, got {error:?}"); };
            assert!(reason.contains("webSocketDebuggerUrl"), "{reason}");
        }
    
        #[tokio::test]
        async fn an_address_nothing_listens_on_is_a_cdp_driver_error() {
            // Nothing listens on a port that was just released.
            let port = TcpListener::bind("127.0.0.1:0")
                .and_then(|listener| listener.local_addr())
                .expect("a free port")
                .port();
            let (_driver, sb) = case_reporting(json!({
                "goog:chromeOptions": { "debuggerAddress": format!("127.0.0.1:{port}") },
            }))
            .await;
    
            let error = sb.devtools_endpoint().await.expect_err("refused");
    
            assert!(matches!(error.kind(), ErrorKind::CdpDriver(_)), "{error:?}");
        }
    
        #[tokio::test]
        async fn a_case_without_a_session_has_no_endpoint() {
            let sb = BaseCase::without_session(BrowserConfig::default());
    
            let error = sb.devtools_endpoint().await.expect_err("not started");
    
            assert!(matches!(error.kind(), ErrorKind::SessionNotStarted), "{error:?}");
        }
}

