
// Additional BaseCase methods to close the parity gap with Python SeleniumBase.
// Included at the end of `base_case.rs` so the code lives in the same module and
// can access private fields and helpers.

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::api::misc_types::OffsetOptions;

/// Escape a string for safe use inside a single-quoted JavaScript literal,
/// without the quotes. Only [`BaseCase::jq_format`] needs this shape; a page
/// script puts a caller's text in with [`crate::js_code::quote`], which
/// builds the whole literal.
fn js_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\'', "\\'")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

/// The offset to give WebDriver for a click at `(x, y)` of an element `size`
/// (width, height) big. WebDriver counts from the centre of the element;
/// Python's `click_with_offset` counts from its top-left corner unless
/// `center` is set (`x = -width / 2 + x`), and the driver then truncates the
/// number to a whole one.
fn offset_from_center((x, y): (i64, i64), (width, height): (f64, f64), center: bool) -> (i64, i64) {
    if center {
        return (x, y);
    }
    (
        (x as f64 - width / 2.0) as i64,
        (y as f64 - height / 2.0) as i64,
    )
}

/// A click offset in whole pixels, as Python gives it to the driver: rounded up
/// when it counts from the top-left corner (`math.ceil`), and cut to a whole
/// number by the driver when it counts from the centre.
fn whole_pixels(offset: f64, center: bool) -> i64 {
    if center {
        offset as i64
    } else {
        offset.ceil() as i64
    }
}

/// How long [`fetch_bytes`] waits for a server, as Python's download does
/// (`timeout=5`) but for the whole exchange and with more patience.
const FETCH_BYTES_TIMEOUT: Duration = Duration::from_secs(30);

/// The body of `url`, fetched with the user agent `agent`; redirects are
/// followed.
///
/// # Errors
///
/// Returns [`ErrorKind::Network`] if the request fails or the answer
/// is not a success status.
async fn fetch_bytes(url: &str, agent: &str) -> Result<Vec<u8>, SeleniumBaseError> {
    let failed = |error: reqwest::Error| SeleniumBaseError::network(url, 0, error.to_string());
    crate::install_tls_provider();
    let client = reqwest::Client::builder()
        .timeout(FETCH_BYTES_TIMEOUT)
        .user_agent(agent)
        .build()
        .map_err(failed)?;
    let response = client.get(url).send().await.map_err(failed)?;
    let status = response.status();
    if !status.is_success() {
        return Err(SeleniumBaseError::network(url, status.as_u16(), status.to_string()));
    }
    Ok(response.bytes().await.map_err(failed)?.to_vec())
}

/// RFC 6238 / RFC 4226 TOTP parameters (30-second window, 6-digit code) and RFC 4648 base32 bit widths.
const TOTP_PERIOD_SECS: u64 = 30;
const TOTP_OFFSET_MASK: u8 = 0x0f;
const TOTP_MSB_MASK: u32 = 0x7f;
const TOTP_MODULUS: u32 = 1_000_000;
const BASE32_BITS_PER_CHAR: u32 = 5;
const BITS_PER_BYTE: u32 = 8;

/// Generate a TOTP code for the given base32-encoded secret at `timestamp`.
fn generate_totp(secret: &str, timestamp: u64) -> Result<String, SeleniumBaseError> {
    let secret = secret.replace([' ', '-'], "").to_uppercase();
    let key = base32_decode(&secret)?;
    let interval = timestamp / TOTP_PERIOD_SECS;
    let counter = interval.to_be_bytes();

    use ring::hmac;
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &key);
    let tag = hmac::sign(&key, &counter);
    let digest = tag.as_ref();

    let offset = (digest[digest.len() - 1] & TOTP_OFFSET_MASK) as usize;
    let truncated = u32::from_be_bytes([
        digest[offset],
        digest[offset + 1],
        digest[offset + 2],
        digest[offset + 3],
    ]) & ((TOTP_MSB_MASK << 24) | 0x00ff_ffff);
    let code = truncated % TOTP_MODULUS;
    Ok(format!("{code:06}"))
}

/// Decode a base32 string (RFC 4648) into bytes.
fn base32_decode(input: &str) -> Result<Vec<u8>, SeleniumBaseError> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut output = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits_left = 0;
    for ch in input.chars() {
        if ch == '=' {
            continue;
        }
        let val = ALPHABET
            .iter()
            .position(|&byte| byte as char == ch)
            .ok_or_else(|| SeleniumBaseError::assertion_failed("invalid base32 character".to_owned()))?
            as u32;
        buffer = (buffer << BASE32_BITS_PER_CHAR) | val;
        bits_left += BASE32_BITS_PER_CHAR;
        if bits_left >= BITS_PER_BYTE {
            bits_left -= BITS_PER_BYTE;
            output.push((buffer >> bits_left) as u8);
        }
    }
    Ok(output)
}

/// The folder downloads are saved in: `./downloaded_files`, as in Python.
fn default_download_dir() -> PathBuf {
    crate::browser::downloads::downloads_dir()
}

/// Waits up to `timeout_secs` for the file at `path` to exist.
///
/// # Errors
///
/// Returns [`ErrorKind::WaitTimeout`] if it is still missing then.
async fn wait_for_file(path: &Path, timeout_secs: u64) -> Result<(), SeleniumBaseError> {
    poll_until_true(
        timeout_secs,
        format!("File '{}' was not found", path.display()),
        || async { Ok(tokio::fs::try_exists(path).await?) },
    )
    .await
}

/// Turns what [`page_scripts::select_by_index_script`] returned into a result.
///
/// # Errors
///
/// Returns [`ErrorKind::AssertionFailed`] naming `css` and `index`
/// for anything but `"ok"`.
fn select_index_outcome(status: &Value, css: &Selector, index: usize) -> Result<(), SeleniumBaseError> {
    let problem = match status.as_str() {
        Some("ok") => return Ok(()),
        Some("no-option") => format!("'{css}' has no option at index {index}"),
        Some("no-select") => format!("'{css}' is not a <select> element"),
        Some("disabled") => format!("option {index} of '{css}' is disabled"),
        _ => format!("option {index} of '{css}' could not be selected"),
    };
    Err(SeleniumBaseError::assertion_failed(problem))
}

/// `text` without one trailing newline, and whether it had one: Python's
/// `press_keys` presses Enter for a trailing `\n` instead of typing it.
fn split_trailing_enter(text: &str) -> (&str, bool) {
    match text.strip_suffix('\n') {
        Some(body) => (body, true),
        None => (text, false),
    }
}

impl BaseCase {

    /// Asserts that two values are equal.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when `first` does
    /// not equal `second`.
    pub fn assert_equal<T: PartialEq + std::fmt::Debug>(
        &self,
        first: T,
        second: T,
    ) -> Result<(), SeleniumBaseError> {
        if first != second {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Expected {:?} to equal {:?}",
                first, second
            )));
        }
        Ok(())
    }

    /// Alias for `assert_equal`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when `first` does
    /// not equal `second`.
    pub fn assert_equals<T: PartialEq + std::fmt::Debug>(
        &self,
        first: T,
        second: T,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_equal(first, second)
    }

    /// Asserts that two values are not equal.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when `first`
    /// equals `second`.
    pub fn assert_not_equal<T: PartialEq + std::fmt::Debug>(
        &self,
        first: T,
        second: T,
    ) -> Result<(), SeleniumBaseError> {
        if first == second {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Expected {:?} to not equal {:?}",
                first, second
            )));
        }
        Ok(())
    }

    /// Alias for `assert_not_equal`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when `first`
    /// equals `second`.
    pub fn assert_not_equals<T: PartialEq + std::fmt::Debug>(
        &self,
        first: T,
        second: T,
    ) -> Result<(), SeleniumBaseError> {
        self.assert_not_equal(first, second)
    }

    /// Asserts that `value` is true.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when `value` is
    /// `false`.
    pub fn assert_true(&self, value: bool) -> Result<(), SeleniumBaseError> {
        if !value {
            return Err(SeleniumBaseError::assertion_failed("Expected true, but got false".to_owned()));
        }
        Ok(())
    }

    /// Asserts that the fallible closure `f` returns an error.
    ///
    /// # Example
    ///
    /// ```rust
    /// use seleniumbase_rs::{BaseCase, SeleniumBaseError};
    ///
    /// fn example(sb: &BaseCase) -> Result<(), SeleniumBaseError> {
    ///     sb.assert_raises(|| Err::<i32, _>("expected failure"))?;
    ///     Ok(())
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when `f` returns
    /// `Ok(_)`.
    pub fn assert_raises<T, E, F>(&self, f: F) -> Result<(), SeleniumBaseError>
    where
        F: FnOnce() -> Result<T, E>,
        E: std::fmt::Debug,
    {
        match f() {
            Ok(_) => Err(SeleniumBaseError::assertion_failed("Expected an error, but the operation succeeded".to_owned())),
            Err(e) => {
                debug!(error = ?e, "assert_raises caught expected error");
                Ok(())
            }
        }
    }

    /// Asserts that `value` is false.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when `value` is
    /// `true`.
    pub fn assert_false(&self, value: bool) -> Result<(), SeleniumBaseError> {
        if value {
            return Err(SeleniumBaseError::assertion_failed("Expected false, but got true".to_owned()));
        }
        Ok(())
    }

    /// Asserts that two references point to the same object.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when `first` and
    /// `second` do not point to the same address.
    pub fn assert_is<T: ?Sized>(&self, first: &T, second: &T) -> Result<(), SeleniumBaseError> {
        if !std::ptr::eq(first, second) {
            return Err(SeleniumBaseError::assertion_failed("Expected references to be identical".to_owned()));
        }
        Ok(())
    }

    /// Asserts that two references do not point to the same object.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when `first` and
    /// `second` point to the same address.
    pub fn assert_is_not<T: ?Sized>(&self, first: &T, second: &T) -> Result<(), SeleniumBaseError> {
        if std::ptr::eq(first, second) {
            return Err(SeleniumBaseError::assertion_failed("Expected references to be different".to_owned()));
        }
        Ok(())
    }

    /// Asserts that `value` is `None`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when `value` is
    /// `Some(_)`.
    pub fn assert_none<T: std::fmt::Debug>(&self, value: Option<T>) -> Result<(), SeleniumBaseError> {
        if value.is_some() {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Expected None, but got {:?}",
                value
            )));
        }
        Ok(())
    }

    /// Asserts that `value` is not `None`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when `value` is
    /// `None`.
    pub fn assert_not_none<T: std::fmt::Debug>(
        &self,
        value: Option<T>,
    ) -> Result<(), SeleniumBaseError> {
        if value.is_none() {
            return Err(SeleniumBaseError::assertion_failed("Expected Some, but got None".to_owned()));
        }
        Ok(())
    }

    /// Asserts that `item` is in `container`, as Python's `assert_in(first,
    /// second)` asserts `first in second`: an element of a slice, an array or a
    /// `Vec`, or a substring (or a character) of a string. See [`Contains`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] naming both when it is
    /// not.
    pub fn assert_in<I, C>(&self, item: I, container: &C) -> Result<(), SeleniumBaseError>
        where
            I: std::fmt::Debug,
            C: ?Sized + std::fmt::Debug + Contains<I>,
        {
            if !container.holds(&item) {
                return Err(SeleniumBaseError::assertion_failed(format!(
                    "Expected {item:?} to be in {container:?}"
                )));
            }
            Ok(())
        }

    /// Asserts that `item` is not in `container`: the other way round from
    /// [`assert_in`](Self::assert_in).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] naming both when it is.
    pub fn assert_not_in<I, C>(&self, item: I, container: &C) -> Result<(), SeleniumBaseError>
        where
            I: std::fmt::Debug,
            C: ?Sized + std::fmt::Debug + Contains<I>,
        {
            if container.holds(&item) {
                return Err(SeleniumBaseError::assertion_failed(format!(
                    "Expected {item:?} to not be in {container:?}"
                )));
            }
            Ok(())
        }

    /// Asserts that `value` is an instance of the type named by `type_name`.
    ///
    /// `type_name` is looked for in the full name of the value's type, so
    /// `"String"` matches `alloc::string::String`. Pass the value itself
    /// (`&count`): a `&dyn Any` has already lost its type.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when the type
    /// name of `value` does not contain `type_name`.
    pub fn assert_is_instance<T: ?Sized>(&self, value: &T, type_name: &str) -> Result<(), SeleniumBaseError> {
        let actual = std::any::type_name_of_val(value);
        if !actual.contains(type_name) {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Expected instance of '{}', but got '{}'",
                type_name, actual
            )));
        }
        Ok(())
    }

    /// Asserts that `value` is not an instance of the type named by `type_name`.
    ///
    /// The name is matched as in [`assert_is_instance`](Self::assert_is_instance).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when the type
    /// name of `value` contains `type_name`.
    pub fn assert_not_is_instance<T: ?Sized>(
        &self,
        value: &T,
        type_name: &str,
    ) -> Result<(), SeleniumBaseError> {
        let actual = std::any::type_name_of_val(value);
        if actual.contains(type_name) {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Expected not instance of '{}', but got '{}'",
                type_name, actual
            )));
        }
        Ok(())
    }

    /// Asserts that two floats are equal within `delta`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when
    /// `(first - second).abs() > delta`.
    pub fn assert_almost_equal(
        &self,
        first: f64,
        second: f64,
        delta: f64,
    ) -> Result<(), SeleniumBaseError> {
        if (first - second).abs() > delta {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Expected {} to be within {} of {}",
                first, delta, second
            )));
        }
        Ok(())
    }

    /// Asserts that two floats are not equal within `delta`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] when
    /// `(first - second).abs() <= delta`.
    pub fn assert_not_almost_equal(
        &self,
        first: f64,
        second: f64,
        delta: f64,
    ) -> Result<(), SeleniumBaseError> {
        if (first - second).abs() <= delta {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Expected {} to not be within {} of {}",
                first, delta, second
            )));
        }
        Ok(())
    }

    /// Asserts that the attribute named `attribute` is present on `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the attribute
    /// is missing, or the errors of [`is_attribute_present`](Self::is_attribute_present).
    pub async fn assert_attribute_present(&mut self, selector: impl Into<Selector>, attribute: &str,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        if !self.is_attribute_present(css, attribute).await? {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Attribute '{}' is not present on element '{}'",
                attribute, css
            )));
        }
        Ok(())
    }

    /// Asserts that the attribute named `attribute` is not present on `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the attribute
    /// is present, or the errors of [`is_attribute_present`](Self::is_attribute_present).
    pub async fn assert_attribute_not_present(&mut self, selector: impl Into<Selector>, attribute: &str,) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        if self.is_attribute_present(css, attribute).await? {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Attribute '{}' is unexpectedly present on element '{}'",
                attribute, css
            )));
        }
        Ok(())
    }

    /// Asserts that `text` appears inside a link (`<a>`) element as a substring.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if no matching
    /// link is found.
    pub async fn assert_partial_link_text(
        &mut self,
        text: &str,
    ) -> Result<(), SeleniumBaseError> {
        if self.find_partial_link_text(text).await?.is_none() {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Partial link text '{}' was not found",
                text
            )));
        }
        let message = demo::braced_message("ASSERT PARTIAL LINK TEXT", text);
        self.demo_assert_success(&message, Some(&Selector::partial_link_text(text)))
            .await;
        Ok(())
    }

    /// Asserts that the current URL does not contain `substring`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if the URL
    /// contains `substring`, or [`ErrorKind::SessionNotStarted`]
    /// / [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if reading the URL fails.
    pub async fn assert_url_not_contains(
        &mut self,
        substring: &str,
    ) -> Result<(), SeleniumBaseError> {
        let url = self.current_url().await?;
        if url.contains(substring) {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Expected URL '{}' to not contain '{}'",
                url, substring
            )));
        }
        Ok(())
    }

    /// Asserts that the current URL matches `regex`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if `regex` is
    /// invalid or the URL does not match, or
    /// [`ErrorKind::SessionNotStarted`] /
    /// [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if reading the URL fails.
    pub async fn assert_url_matches(
        &mut self,
        regex: &str,
    ) -> Result<(), SeleniumBaseError> {
        let re = regex::Regex::new(regex)
            .map_err(|e| SeleniumBaseError::assertion_failed(format!("{e:#}")).with_source(e))?;
        let url = self.current_url().await?;
        if !re.is_match(&url) {
            return Err(SeleniumBaseError::assertion_failed(format!(
                "Expected URL '{}' to match regex '{}'",
                url, regex
            )));
        }
        Ok(())
    }

    /// Returns the first `<a>` element whose full visible text equals `text`, if any.
    ///
    /// # Errors
    ///
    /// Currently never returns an error; a missing link or lookup failure yields `Ok(None)`.
    pub async fn find_link_text(
        &mut self,
        text: &str,
    ) -> Result<Option<Element>, SeleniumBaseError> {
        let selector = Selector::link_text(text);
        match self.session.find(selector).await {
            Ok(el) => Ok(Some(el)),
            Err(_) => Ok(None),
        }
    }

    /// Returns the first `<a>` element whose visible text contains `text`, if any.
    ///
    /// # Errors
    ///
    /// Currently never returns an error; a missing link or lookup failure yields `Ok(None)`.
    pub async fn find_partial_link_text(
        &mut self,
        text: &str,
    ) -> Result<Option<Element>, SeleniumBaseError> {
        let selector = Selector::partial_link_text(text);
        match self.session.find(selector).await {
            Ok(el) => Ok(Some(el)),
            Err(_) => Ok(None),
        }
    }

    /// Waits up to the default timeout ([`set_timeout`](Self::set_timeout))
    /// for the element at `selector` to be displayed with exactly `text` as its text
    /// (ignoring whitespace at the ends), and returns it. The text comes first
    /// and the selector second, as in Python's `find_exact_text(text,
    /// selector)`; pass `"body"` to look at the whole page.
    /// The text of an `<input>` or a `<textarea>` is its value, as in Python.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element does not show
    /// that text when the timeout ends.
    pub async fn find_exact_text(&self,
    text: &str, selector: impl Into<Selector>) -> Result<Element, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.find_with_visible_text(TextMatch::Exact, text, css)
            .await
    }

    /// Waits up to the default timeout ([`set_timeout`](Self::set_timeout))
    /// for the element at `selector` to be displayed with text that contains `text`,
    /// and returns it. Text that is hidden (`display: none`) does not count.
    /// The text comes first and the selector second, as in Python's
    /// `find_text(text, selector)`; pass `"body"` to look at the whole page.
    /// The text of an `<input>` or a `<textarea>` is its value, as in Python.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element does not show
    /// that text when the timeout ends.
    pub async fn find_text(&self, text: &str, selector: impl Into<Selector>) -> Result<Element, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.find_with_visible_text(TextMatch::Contains, text, css)
            .await
    }

    /// Waits up to the default timeout ([`set_timeout`](Self::set_timeout))
    /// for the element at `selector` to be displayed with text that is not blank, and
    /// returns it. Corresponds to Python's `find_non_empty_text(selector)`;
    /// pass `"body"` to look at the whole page.
    /// The text of an `<input>` or a `<textarea>` is its value, as in Python.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element shows no text
    /// when the timeout ends.
    pub async fn find_non_empty_text(&self, selector: impl Into<Selector>) -> Result<Element, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.find_with_visible_text(TextMatch::NonEmpty, "", css)
            .await
    }

    /// Polls, for up to the default timeout, until the element `css` is
    /// displayed with text that `kind` finds in `text`, and returns it.
    async fn find_with_visible_text(&self,
    kind: TextMatch,
    text: &str, css: &Selector, ) -> Result<Element, SeleniumBaseError> { self.check_time_limit()?;
    let selector = shadow_find::checked(css)?;
    let what = match kind {
        TextMatch::Contains => format!("Text '{text}' was not visible in '{css}'"),
        TextMatch::Exact => format!("Exact text '{text}' was not visible in '{css}'"),
        TextMatch::NonEmpty => format!("Non-empty text was not visible in '{css}'"),
    };
    poll_until_found(self.default_wait_secs(), what, || {
        let selector = selector.clone();
        async move {
            let Ok(element) = self.session.find(selector).await else {
                return Ok(Polled::Pending { seen: None });
            };
            if !Self::elem_is_visible(&element, VisibilityOnError::Hidden, "wait_for_text").await {
                return Ok(Polled::Pending { seen: None });
            }
            let shown = Self::elem_text_or_log(&element, "wait_for_text").await;
            Ok(if kind.holds(&shown, text) {
                Polled::Found(element)
            } else {
                Polled::Pending {
                    seen: Some(format!("last text: '{shown}'")),
                }
            })
        }
    })
    .await }

    /// Returns all currently visible elements matching `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, [`ErrorKind::InvalidSelector`] for an invalid
    /// selector, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if querying elements fails.
    pub async fn find_visible_elements(&mut self, selector: impl Into<Selector>) -> Result<Vec<Element>, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        let selector = shadow_find::checked(css)?;
        let all = self.session.find_all(selector).await?;
        let mut visible = Vec::new();
        for el in all {
            if Self::elem_is_visible(&el, VisibilityOnError::Hidden, "find_visible_elements").await
            {
                visible.push(el);
            }
        }
        Ok(visible)
    }

    /// The element `script` returns (`return document.querySelector(..);`) as
    /// an `Element` called `name`, or `None` if it returns none.
    ///
    /// A WebDriver session gets an element reference back from the script. A
    /// CDP session cannot be handed a node, so the script's node is marked in
    /// the page and looked up by the mark.
    async fn element_from_script(
        &mut self,
        script: &str,
        name: String,
    ) -> Result<Option<Element>, SeleniumBaseError> {
        if self.session.pure_cdp_page().is_none() {
            let result = self.execute_script(script).await?;
            return self.element_from_script_result(result, name).await;
        }
        let mark_attr = format!("sb-find-mark-{}", rand::rng().random::<u64>());
        let marked = format!(
            "var __found = (function() {{ {script}\n}})(); \
             if (!__found || !__found.setAttribute) {{ return false; }} \
             __found.setAttribute('{mark_attr}', '1'); return true;"
        );
        if self.execute_script(&marked).await? != Value::Bool(true) {
            return Ok(None);
        }
        let selector = Selector::css(format!("[{mark_attr}='1']"));
        let Ok(element) = self.session.find(selector).await else {
            return Ok(None);
        };
        if let Err(error) = element
            .run_script(
                "arguments[0].removeAttribute(arguments[1]);",
                &[Value::String(mark_attr)],
            )
            .await
        {
            tracing::debug!(%error, "failed to remove temporary shadow-find marker attribute");
        }
        Ok(Some(element.named(name)))
    }

    /// Helper to convert a WebDriver element JSON response into an `Element` called `name`: the
    /// temporary marker it is looked up by is taken off again, so it cannot name the element.
    async fn element_from_script_result(
        &mut self,
        result: Value,
        name: String,
    ) -> Result<Option<Element>, SeleniumBaseError> {
        if result.is_null() {
            return Ok(None);
        }
        // Re-query by a generated unique selector. This is the safest portable
        // way to turn a JS element reference into an Element usable by the driver.
        let mark: u64 = rand::rng().random::<u64>();
        let mark_attr = format!("sb-find-mark-{}", mark);
        let script = format!(
            "var el = arguments[0]; if (el && el.setAttribute) el.setAttribute('{}', '1');",
            mark_attr
        );
        self.session.webdriver()?
            .execute(&script, vec![result.clone()])
            .await?;
        let selector = Selector::css(format!("[{}='1']", mark_attr));
        match self.session.find(selector).await {
            Ok(el) => {
                // Remove the marker attribute.
                if let Err(error) = el
                    .run_script(
                        "arguments[0].removeAttribute(arguments[1]);",
                        &[Value::String(mark_attr)],
                    )
                    .await
                {
                    tracing::debug!(%error, "failed to remove temporary script-result marker attribute");
                }
                Ok(Some(el.named(name)))
            }
            Err(error) => {
                tracing::debug!(%error, "element marked from script result was no longer present");
                Ok(None)
            }
        }
    }

    /// Returns true if the element at `selector` has the attribute `attribute`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, [`ErrorKind::InvalidSelector`] if `selector`
    /// is invalid, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if inspecting the element fails.
    pub async fn is_attribute_present(&self, selector: impl Into<Selector>, attribute: &str,) -> Result<bool, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        if self.is_shadow_selector(css.as_str()) {
            // A script's querySelector cannot cross a shadow root; the session can.
            let Ok(element) = self.session.find(shadow_find::checked(css)?).await else {
                return Ok(false);
            };
            return Ok(match element.as_webdriver_element() {
                            Some(raw) => raw.attr(attribute).await?.is_some(),
                            None => element.attribute(attribute).await?.is_some(),
                        });
        }
        let script = format!(
            "var el = document.querySelector({}); return !!(el && el.hasAttribute({}));",
            quote(css.as_str()),
            quote(attribute)
        );
        match self.execute_script(&script).await? {
            Value::Bool(v) => Ok(v),
            _ => Ok(false),
        }
    }

    /// The work of `wait_for_attribute` and `wait_for_attribute_not_present`.
    pub(crate) async fn run_wait_for_attribute(&self, css: &Selector, attribute: &str,
    value: Option<&str>,
    timeout: Option<Duration>,
    absent: bool,) -> Result<(), SeleniumBaseError> { let seconds = self.wait_secs(timeout);
    let with = value.map_or_else(String::new, |value| format!(" with the value '{value}'"));
    let failure = if absent {
        format!("Attribute '{attribute}'{with} was still present on '{css}'")
    } else {
        format!("Attribute '{attribute}'{with} was not present on '{css}'")
    };
    poll_until_true(seconds, failure, || async {
        Ok(self.attribute_matches(css, attribute, value).await? != absent)
    })
    .await }
    
    /// Whether the element `css` picks has the attribute `attribute` and, if
    /// `value` is given, that value of it.
    async fn attribute_matches(&self, css: &Selector, attribute: &str,
    value: Option<&str>,) -> Result<bool, SeleniumBaseError> { let wanted = value.map_or_else(|| "null".to_owned(), quote);
    let script = format!(
        "var el = document.querySelector({}); \
         if (!el || !el.hasAttribute({})) {{ return false; }} \
         var wanted = {wanted}; \
         return wanted === null || el.getAttribute({}) === wanted;",
        quote(css.as_str()),
        quote(attribute),
        quote(attribute)
    );
    match self.execute_script(&script).await? {
        Value::Bool(v) => Ok(v),
        _ => Ok(false),
    } }

    /// Scrolls the element at `selector` into view using `scrollIntoView()`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn scroll_into_view(&self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("scroll_into_view", css, None);
        let script = format!(
            "document.querySelector({}).scrollIntoView();",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Alias for `scroll_into_view`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`scroll_into_view`](Self::scroll_into_view).
    pub async fn scroll_to_element(&self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.scroll_into_view(css).await
    }

    /// Scrolls to the element at `selector` with smooth behavior.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn slow_scroll_to(&self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("slow_scroll_to", css, None);
        let script = format!(
            "document.querySelector({}).scrollIntoView({{behavior: 'smooth'}});",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Alias for `slow_scroll_to`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`slow_scroll_to`](Self::slow_scroll_to).
    pub async fn slow_scroll_to_element(&self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.slow_scroll_to(css).await
    }

    /// Scrolls the page to the vertical position `y`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn scroll_to_y(&self, y: i64) -> Result<(), SeleniumBaseError> {
        self.execute_script(&format!("window.scrollTo(0, {y});"))
            .await?;
        Ok(())
    }

    /// Scrolls the page to the horizontal position `x`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn scroll_to_x(&self, x: i64) -> Result<(), SeleniumBaseError> {
        self.execute_script(&format!("window.scrollTo({x}, 0);"))
            .await?;
        Ok(())
    }

    /// Scrolls the page to the position `(x, y)`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn scroll_to_xy(&self, x: i64, y: i64) -> Result<(), SeleniumBaseError> {
        self.execute_script(&format!("window.scrollTo({x}, {y});"))
            .await?;
        Ok(())
    }

    /// Scrolls horizontally by `delta_x` pixels.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn scroll_by_x(&self, delta_x: i64) -> Result<(), SeleniumBaseError> {
        self.execute_script(&format!("window.scrollBy({delta_x}, 0);"))
            .await?;
        Ok(())
    }

    /// Selects the `<option>` at zero-based `index` of the `<select>` `css`,
    /// and fires `input` and `change` so the page reacts as it would to a
    /// user's choice. Corresponds to Python's `select_option_by_index`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if `css` is not a
    /// `<select>`, has no option at `index`, or that option is disabled; the
    /// selection is left as it was.
    pub async fn select_option_by_index(
        &mut self,
        selector: impl Into<Selector>,
        index: usize,
    ) -> Result<(), SeleniumBaseError> {
        self.select_option_by_index_inner(&selector.into(), index, None)
            .await
    }

    /// Selects the `<option>` at zero-based `index` of `selector`, waiting at
    /// most `timeout` for the element to appear instead of the case's default
    /// timeout.
    ///
    /// # Errors
    ///
    /// As [`select_option_by_index`](Self::select_option_by_index).
    pub async fn select_option_by_index_with_timeout(
        &mut self,
        selector: impl Into<Selector>,
        index: usize,
        timeout: Duration,
    ) -> Result<(), SeleniumBaseError> {
        self.select_option_by_index_inner(&selector.into(), index, Some(timeout))
            .await
    }

    async fn select_option_by_index_inner(
        &mut self,
        css: &Selector,
        index: usize,
        timeout: Option<Duration>,
    ) -> Result<(), SeleniumBaseError> {
        self.await_ready_within(css, Ready::Present, self.wait_secs(timeout))
            .await?;
        self.record_selector("select_option_by_index", css, Some(&index.to_string()));
        let status = self
            .execute_script(&page_scripts::select_by_index_script(css.as_str(), index))
            .await?;
        select_index_outcome(&status, css, index)
    }

    /// Returns all elements matching `css`, as Python's `select_all` does:
    /// there it is another name for `find_elements`. To select every option
    /// of a multi-select, use
    /// [`select_all_options`](Self::select_all_options).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`find_elements`](Self::find_elements).
    pub async fn select_all(&mut self, selector: impl Into<Selector>) -> Result<Vec<Element>, SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.find_elements(css).await
    }

    /// Selects all `<option>` elements in the `<select>` at `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn select_all_options(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("select_all_options", css, None);
        let script = format!(
            "var s = document.querySelector({}); if (s) {{ for (var i = 0; i < s.options.length; i++) s.options[i].selected = true; s.dispatchEvent(new Event('change')); }}",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Alias for `unselect_all`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`unselect_all`](Self::unselect_all).
    pub async fn deselect_all(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.unselect_all(css).await
    }

    /// Unselects all `<option>` elements in the `<select>` at `css`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if executing the script fails.
    pub async fn unselect_all(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.record_selector("unselect_all", css, None);
        let script = format!(
            "var s = document.querySelector({}); if (s) {{ for (var i = 0; i < s.options.length; i++) s.options[i].selected = false; s.dispatchEvent(new Event('change')); }}",
            quote(css.as_str())
        );
        self.execute_script(&script).await?;
        Ok(())
    }

    /// Selects the `<option>` at `css` only if it is not already selected.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`is_selected`](Self::is_selected) and [`click`](Self::click).
    pub async fn select_if_unselected(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        if !self.is_selected(css).await? {
            self.click(css).await?;
        }
        Ok(())
    }

    /// Unselects the `<option>` at `css` only if it is already selected.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`is_selected`](Self::is_selected) and [`click`](Self::click).
    pub async fn unselect_if_selected(&mut self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        if self.is_selected(css).await? {
            self.click(css).await?;
        }
        Ok(())
    }

    /// Switches focus to the tab/window with index `index` (0-based).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if `index` is out
    /// of bounds, [`ErrorKind::SessionNotStarted`] if no
    /// session is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if reading handles or switching fails.
    pub async fn switch_to_tab(&self, index: usize) -> Result<(), SeleniumBaseError> {
        let handles = self.all_window_handles().await?;
        let handle = handles.get(index).ok_or_else(|| {
            SeleniumBaseError::assertion_failed(format!("No tab at index {}", index))
        })?;
        self.session.switch_to_window(handle).await
    }

    /// Switches focus to the first tab/window.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`switch_to_tab`](Self::switch_to_tab).
    pub async fn switch_to_default_tab(&self) -> Result<(), SeleniumBaseError> {
        self.switch_to_tab(0).await
    }

    /// Switches focus to the most recently opened tab/window.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::AssertionFailed`] if no windows are
    /// open, [`ErrorKind::SessionNotStarted`] if no session is
    /// active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if reading handles or switching fails.
    pub async fn switch_to_newest_tab(&self) -> Result<(), SeleniumBaseError> {
        let handles = self.all_window_handles().await?;
        let last = handles.last().ok_or_else(|| {
            SeleniumBaseError::assertion_failed("No windows available".to_owned())
        })?;
        self.session.switch_to_window(last).await
    }

    /// Returns all open window/tab handles.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if querying handles fails.
    pub async fn all_window_handles(&self) -> Result<Vec<String>, SeleniumBaseError> {
            self.session.window_handles().await
        }

    /// Returns the handle of the currently focused window/tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::SessionNotStarted`] if no session
    /// is active, or [`ErrorKind::WebDriver`] /
    /// [`ErrorKind::CdpDriver`] if querying the current handle fails.
    pub async fn current_window_handle(&self) -> Result<String, SeleniumBaseError> {
            self.session.window_handle().await
        }
    
    /// Raises the z-index of the element at `selector` to 999999 once it is visible.
    /// Use it when a click fails with "Other element would receive the
    /// click". Corresponds to Python's `bring_to_front(selector)`. To bring
    /// the browser window forward, see
    /// [`bring_active_window_to_front`](Self::bring_active_window_to_front).
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::WaitTimeout`] if the element does not
    /// become visible.
    pub async fn bring_to_front(&self, selector: impl Into<Selector>) -> Result<(), SeleniumBaseError> {
        let css: &Selector = &selector.into();
        self.await_ready(css, Ready::Visible).await?;
        let found = self
            .execute_script(&page_scripts::bring_to_front_script(css.as_str()))
            .await?;
        if found.as_bool() != Some(true) {
            return Err(SeleniumBaseError::element_not_found(css.to_string()));
        }
        Ok(())
    }

    /// Focuses the current browser window.
    pub(crate) async fn focus_window(&self) -> Result<(), SeleniumBaseError> {
            if let Some(page) = self.session.pure_cdp_page() {
                return page.bring_to_front().await;
            }
            self.session
                .webdriver()?
                .execute("window.focus();", vec![])
                .await.map_err(SeleniumBaseError::from)?;
            Ok(())
        }

}
