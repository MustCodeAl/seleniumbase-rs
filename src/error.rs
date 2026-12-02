use std::time::Duration;
#[cfg(feature = "webdriver")]
use thirtyfour::error::{WebDriverError, WebDriverErrorInner};
use thiserror::Error;

/// Shorthand result type used throughout the crate.
pub type Result<T> = std::result::Result<T, SeleniumBaseError>;

/// What went wrong: the [`kind`](SeleniumBaseError::kind) of a [`SeleniumBaseError`].
///
/// Match on it through [`SeleniumBaseError::kind`]; the enum is `#[non_exhaustive]`, so a
/// kind added later is not a breaking change and a `match` needs a `_` arm. The structured
/// kinds carry what the failure was about (selectors, URLs, binary
/// paths, durations, HTTP status codes) so errors are actionable for both
/// humans and retry logic.
///
/// `{}` prints the kind's message, the text the error prints too.
/// The advice for each kind is [`SeleniumBaseError::hint`].
/// A kind becomes an error with `SeleniumBaseError::from(kind)` or one of its constructors.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ErrorKind {
    // ------------------------------------------------------------------
    // Element interactions (structured)
    // ------------------------------------------------------------------
    /// The requested element could not be located.
    #[error("element not found: {selector} (strategy: {strategy})")]
    ElementNotFound { selector: String, strategy: String },

    /// The element was located but is not currently interactable.
    #[error("element not interactable: {selector} ({reason})")]
    ElementNotInteractable { selector: String, reason: String },

    /// A previously located element became stale before it could be used.
    #[error("stale element reference: {selector}")]
    StaleElement { selector: String },

    /// A strict locator matched more than one element, so it did not guess
    /// which one was meant.
    #[error("strict mode violation: {selector} matched {count} elements")]
    StrictModeViolation { selector: String, count: usize },

    /// The selector string itself is malformed or unsupported.
    #[error("invalid selector: {0}")]
    InvalidSelector(String),

    // ------------------------------------------------------------------
    // Waits and timeouts
    // ------------------------------------------------------------------
    /// A wait condition timed out.
    #[error("wait timeout: {0}")]
    WaitTimeout(String),

    // ------------------------------------------------------------------
    // Browser lifecycle (structured)
    // ------------------------------------------------------------------
    /// The browser process could not be started.
    #[error("failed to launch browser binary '{binary}': {reason}")]
    BrowserLaunch { binary: String, reason: String },

    /// The browser session disconnected unexpectedly.
    #[error("browser disconnected: {reason}")]
    BrowserDisconnected { reason: String },

    /// An operation was attempted before a session was started.
    #[error("no active browser session")]
    SessionNotStarted,

    /// Navigation to a URL failed.
    #[error("navigation to '{url}' failed: {reason}")]
    Navigation { url: String, reason: String },

    // ------------------------------------------------------------------
    // WebDriver / CDP / Playwright backends
    // ------------------------------------------------------------------
    /// The WebDriver engine's driver failed a command, or could not be reached.
    ///
    /// [`DriverError::kind`] says what kind of failure the driver reported, and the
    /// [`DriverError`] is the [`source`](std::error::Error::source) of the error. Two of its
    /// answers are not this kind, because they need no context: `invalid session id` is
    /// [`BrowserDisconnected`](Self::BrowserDisconnected) and `invalid selector` is
    /// [`InvalidSelector`](Self::InvalidSelector).
    #[error("webdriver command failed: {0}")]
    WebDriver(#[source] DriverError),

    /// The Chrome DevTools Protocol backend returned an error.
    #[error("CDP driver error: {0}")]
    CdpDriver(String),

    /// The Playwright backend returned an error.
    #[error("playwright error: {0}")]
    Playwright(String),

    // ------------------------------------------------------------------
    // Stealth and patching (structured)
    // ------------------------------------------------------------------
    /// A binary patch operation failed.
    #[error("binary patch failed for '{path}': {reason}")]
    Patcher { path: String, reason: String },

    /// A stealth / anti-detection operation failed.
    #[error("stealth error: {reason}")]
    Stealth { reason: String },

    // ------------------------------------------------------------------
    // Network and I/O
    // ------------------------------------------------------------------
    /// A network request failed.
    #[error("network request to '{url}' failed ({status}): {reason}")]
    Network {
        url: String,
        status: u16,
        reason: String,
    },

    /// A file download failed.
    #[error("download failed for '{url}': {reason}")]
    Download { url: String, reason: String },

    /// An operating-system I/O call failed; `?` on a [`std::io::Error`] gives this kind,
    /// and the error is the [`source`](std::error::Error::source).
    #[error("I/O error: {0}")]
    Io(#[source] std::io::Error),

    // ------------------------------------------------------------------
    // Data parsing and serialization
    // ------------------------------------------------------------------
    /// JSON could not be read or written; `?` on a [`serde_json::Error`] gives this kind,
    /// and the error is the [`source`](std::error::Error::source).
    #[error("JSON error: {0}")]
    Json(#[source] serde_json::Error),

    /// Parsing an unstructured value failed.
    #[error("parse error: expected {expected}, got '{input}'")]
    Parse { input: String, expected: String },

    // ------------------------------------------------------------------
    // Configuration and assertions
    // ------------------------------------------------------------------
    /// The supplied configuration is invalid.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    /// An assertion failed.
    #[error("assertion failed: {0}")]
    AssertionFailed(String),

    /// The requested operation is not supported in the current configuration.
    #[error("unsupported operation: {0}")]
    Unsupported(String),

    // ------------------------------------------------------------------
    // Specialized subsystems
    // ------------------------------------------------------------------
    /// GUI input simulation failed.
    #[error("GUI input error: {0}")]
    Gui(String),

    /// A CAPTCHA widget was found and pressed but the page never showed it
    /// cleared.
    #[error("{captcha} was not cleared after {attempts} attempt(s): {reason}")]
    Captcha {
        /// The widget, such as `Cloudflare Turnstile`.
        captcha: String,
        /// How many times it was pressed.
        attempts: u32,
        /// What was seen instead of a cleared widget.
        reason: String,
    },

    /// Screenshot capture failed.
    #[error("screenshot error: {0}")]
    Screenshot(String),

    /// PDF generation or extraction failed.
    #[error("PDF error: {0}")]
    Pdf(String),

    /// Multi-factor authentication / TOTP error.
    #[error("authentication error: {0}")]
    Authentication(String),

    /// MCP server tool execution failed.
    #[error("MCP tool '{tool}' failed: {reason}")]
    Mcp { tool: String, reason: String },

    /// Python-to-Rust migration/import error.
    #[error("Python migration error: {0}")]
    PythonMigration(String),

    /// Browser test lifecycle helper encountered a failure.
    #[error("browser test lifecycle failed: {0}")]
    TestLifecycle(String),

    /// The embedded results or profile database failed. When the database driver failed, its
    /// error is the [`source`](std::error::Error::source) and the text is its message.
    #[error("database error: {0}")]
    Database(String),

    /// A plugin (feature `plugins`) refused to go on, or one of its
    /// hooks failed, so the launch or the tab it was preparing was stopped. An error
    /// converted from a plugin error keeps it as the [`source`](std::error::Error::source).
    #[error("plugin error: {reason}")]
    Plugin {
        /// The plugin's name, or empty when the error does not name one.
        plugin: String,
        /// What went wrong, as the plugin set reported it.
        reason: String,
    },

    /// An operation failed. `context` names the step, and the cause is the
    /// [`source`](std::error::Error::source) of the [`SeleniumBaseError`], whose `{}`
    /// prints `context: cause`.
    ///
    /// [`ResultExt::sb_context`] makes it. The category, exit status, hint and predicates of
    /// the error are those of the cause when the cause is a [`SeleniumBaseError`].
    #[error("{context}")]
    Context {
        /// What the caller was doing.
        context: String,
    },
}

/// The error of every fallible call in this crate: an [`ErrorKind`] and, when it has one, the
/// error that caused it.
///
/// [`kind`](Self::kind) says what went wrong; [`source`](std::error::Error::source) is the
/// error it was converted from (an I/O, JSON, WebDriver, plugin or database error) or the
/// cause it was made with ([`new`](Self::new), [`ResultExt::sb_context`]). The constructors
/// (`element_not_found`, `invalid_config`, `wait_timeout`, ...) and
/// `SeleniumBaseError::from(kind)` make one without a cause.
///
/// `{}` prints the kind's message (for an [`ErrorKind::Context`], `context: cause`); `{:?}`
/// prints the message and the [`hint`](Self::hint), which is what a `main` that returns
/// `Result<(), SeleniumBaseError>` shows when it fails.
///
/// The error is three words wide, a boxed kind and an optional boxed cause, and it is
/// [`Send`] and [`Sync`], so a `Result` stays small and can move to another task.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::{ErrorKind, ResultExt, SeleniumBaseError};
///
/// /// Whether `error` means the element was not on the page.
/// fn not_there(error: &SeleniumBaseError) -> bool {
///     matches!(error.kind(), ErrorKind::ElementNotFound { .. })
/// }
///
/// let error = SeleniumBaseError::element_not_found("#buy");
/// assert!(not_there(&error));
/// assert_eq!((error.category(), error.exit_code()), ("element_not_found", 3));
///
/// // A step named with `sb_context` keeps the error it wraps.
/// let failed: Result<(), SeleniumBaseError> = Err(error);
/// let error = failed.sb_context("buying the book").unwrap_err();
/// assert_eq!(error.to_string(), "buying the book: element not found: #buy (strategy: css selector)");
/// assert_eq!(error.exit_code(), 3);
/// ```
pub struct SeleniumBaseError {
    kind: Box<ErrorKind>,
    source: Option<Box<dyn std::error::Error + Send + Sync + 'static>>,
    #[cfg(feature = "error-backtrace")]
    backtrace: Option<Box<std::backtrace::Backtrace>>,
}

/// A backtrace of where the error was made, when `RUST_LIB_BACKTRACE` or `RUST_BACKTRACE` asks
/// for one (see [`std::backtrace::Backtrace::capture`]); `None` otherwise.
#[cfg(feature = "error-backtrace")]
fn capture_backtrace() -> Option<Box<std::backtrace::Backtrace>> {
    let backtrace = std::backtrace::Backtrace::capture();
    (backtrace.status() == std::backtrace::BacktraceStatus::Captured).then(|| Box::new(backtrace))
}

/// An error of this kind, with no cause.
impl From<ErrorKind> for SeleniumBaseError {
    fn from(kind: ErrorKind) -> Self {
        Self {
            kind: Box::new(kind),
            source: None,
            #[cfg(feature = "error-backtrace")]
            backtrace: capture_backtrace(),
        }
    }
}

/// `?` on an I/O result gives [`ErrorKind::Io`], which keeps the error.
impl From<std::io::Error> for SeleniumBaseError {
    fn from(error: std::io::Error) -> Self {
        ErrorKind::Io(error).into()
    }
}

/// `?` on a JSON result gives [`ErrorKind::Json`], which keeps the error.
impl From<serde_json::Error> for SeleniumBaseError {
    fn from(error: serde_json::Error) -> Self {
        ErrorKind::Json(error).into()
    }
}

/// The kind's message; for an [`ErrorKind::Context`] with a cause, `context: cause`.
impl std::fmt::Display for SeleniumBaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&*self.kind, &self.source) {
            (ErrorKind::Context { context }, Some(cause)) => write!(f, "{context}: {cause}"),
            (kind, _) => std::fmt::Display::fmt(kind, f),
        }
    }
}

/// The source is the cause the error was made with or, when it has none, the error its kind
/// holds (I/O, JSON, WebDriver).
impl std::error::Error for SeleniumBaseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.source {
            Some(cause) => Some(&**cause),
            None => std::error::Error::source(&*self.kind),
        }
    }
}

/// What the driver (chromedriver, geckodriver, msedgedriver, ...) answered when it failed a
/// command: what [`ErrorKind::WebDriver`] holds.
///
/// [`kind`](Self::kind) says what kind of failure it was, in this crate's words, and
/// [`message`](Self::message) is the driver's own text, which `{}` prints. The error of the
/// WebDriver library that carried the answer is kept as the
/// [`source`](std::error::Error::source); no public item names its type.
///
/// Two answers are not here, because they need no context and have a variant of their own:
/// `invalid session id` is [`ErrorKind::BrowserDisconnected`] and `invalid selector` is
/// [`ErrorKind::InvalidSelector`].
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::{DriverErrorKind, ErrorKind, SeleniumBaseError};
///
/// /// Whether a failed alert call only found that no alert was open.
/// fn no_alert_was_open(error: &SeleniumBaseError) -> bool {
///     matches!(
///         error.kind(),
///         ErrorKind::WebDriver(driver) if driver.kind() == DriverErrorKind::AlertNotFound
///     )
/// }
///
/// assert!(!no_alert_was_open(&SeleniumBaseError::session_not_started()));
/// ```
#[derive(Debug, Error)]
#[error("{message}")]
pub struct DriverError {
    kind: DriverErrorKind,
    message: String,
    #[source]
    source: Option<Box<dyn std::error::Error + Send + Sync + 'static>>,
}

impl DriverError {
    /// What kind of failure the driver reported.
    #[must_use]
    pub fn kind(&self) -> DriverErrorKind {
        self.kind
    }

    /// The driver's own words for the failure.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// A driver error of `kind` that says `message`, with no WebDriver library error behind it.
    #[cfg_attr(
        all(not(feature = "mcp-server"), not(test)),
        expect(
            dead_code,
            reason = "only the dev MCP server builds a DriverError by hand"
        )
    )]
    pub(crate) fn new(kind: DriverErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            source: None,
        }
    }

    /// The answer `error` carries, with the error kept as the source.
    #[cfg(feature = "webdriver")]
    fn of(error: WebDriverError) -> Self {
        Self {
            kind: driver_kind(&error),
            message: error.to_string(),
            source: Some(Box::new(error)),
        }
    }

    /// The message on one line, without the page data and the stack trace the driver adds:
    /// what a variant that holds a short reason carries.
    #[cfg(feature = "webdriver")]
    pub(crate) fn summary(&self) -> String {
        summary(&self.message)
    }
}

/// What kind of failure the driver reported for a command: the cases of
/// [`DriverError::kind`].
///
/// Where a variant of [`SeleniumBaseError`] means the same thing, the kind has its name: the
/// variant is what this crate found out (with the selector, or the browser), the kind is what
/// the driver said. The enum is `#[non_exhaustive]`, so a case added later is not a breaking
/// change; match with a `_` arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DriverErrorKind {
    /// No element matched (`no such element`). Python's `NoSuchElementException`.
    ElementNotFound,
    /// The element is no longer in the page (`stale element reference`). Python's
    /// `StaleElementReferenceException`.
    StaleElement,
    /// The element cannot be used: it is hidden or disabled, another element covers it
    /// (`element click intercepted`), it is in an invalid state or its move target is out of
    /// bounds. Python's `ElementNotInteractableException`, `ElementClickInterceptedException`,
    /// `InvalidElementStateException` and `MoveTargetOutOfBoundsException`.
    ElementNotInteractable,
    /// There is no such iframe (`no such frame`). Python's `NoSuchFrameException`.
    FrameNotFound,
    /// There is no such window or tab (`no such window`). Python's `NoSuchWindowException`.
    WindowNotFound,
    /// No alert is open (`no such alert`). Python's `NoAlertPresentException`.
    AlertNotFound,
    /// The page has no cookie of that name (`no such cookie`). Python's `get_cookie` answers
    /// `None` for it, and so does this crate's.
    CookieNotFound,
    /// A script the page ran threw an error (`javascript error`).
    ScriptFailed,
    /// The driver's command or script ran out of time (`timeout`, `script timeout`). This is
    /// not [`ErrorKind::WaitTimeout`]: that one is a wait of this crate running out.
    /// Python's `TimeoutException`.
    TimedOut,
    /// The driver could not start the browser (`session not created`). Python's
    /// `SessionNotCreatedException`.
    BrowserLaunch,
    /// The driver refused an argument of the command: a URL it cannot parse, a cookie for
    /// another domain, a value of the wrong type. Python's `InvalidArgumentException`.
    InvalidArgument,
    /// The driver could not be reached, or its answer did not arrive. Python's
    /// `WebDriverException`.
    Unreachable,
    /// Any other answer, and any case the WebDriver library adds later. Python's
    /// `WebDriverException`.
    Other,
}

/// What kind of failure `error` is.
///
/// The WebDriver library's enum is `#[non_exhaustive]`, so a case this crate does not know is
/// [`DriverErrorKind::Other`].
#[cfg(feature = "webdriver")]
pub(crate) fn driver_kind(error: &WebDriverError) -> DriverErrorKind {
    use DriverErrorKind as Kind;
    use WebDriverErrorInner as Inner;
    match error.as_inner() {
        Inner::NoSuchElement(_) => Kind::ElementNotFound,
        Inner::StaleElementReference(_) => Kind::StaleElement,
        Inner::ElementNotInteractable(_)
        | Inner::ElementClickIntercepted(_)
        | Inner::InvalidElementState(_)
        | Inner::MoveTargetOutOfBounds(_) => Kind::ElementNotInteractable,
        Inner::NoSuchFrame(_) => Kind::FrameNotFound,
        Inner::NoSuchWindow(_) => Kind::WindowNotFound,
        Inner::NoSuchAlert(_) => Kind::AlertNotFound,
        Inner::NoSuchCookie(_) => Kind::CookieNotFound,
        Inner::JavascriptError(_) => Kind::ScriptFailed,
        Inner::Timeout(_) | Inner::WebDriverTimeout(_) | Inner::ScriptTimeout(_) => Kind::TimedOut,
        Inner::SessionNotCreated(_) => Kind::BrowserLaunch,
        Inner::InvalidArgument(_)
        | Inner::InvalidUrl(_)
        | Inner::InvalidCookieDomain(_)
        | Inner::UnableToSetCookie(_) => Kind::InvalidArgument,
        Inner::RequestFailed(_) | Inner::HttpError(_) | Inner::IoError(_) => Kind::Unreachable,
        _ => Kind::Other,
    }
}

/// `message` on one line: without the page data and the stack trace that the driver adds, and
/// with its lines joined by single spaces.
#[cfg(feature = "webdriver")]
fn summary(message: &str) -> String {
    message
        .lines()
        .take_while(|line| {
            let line = line.trim_start();
            !(line.starts_with("Stacktrace:") || line.starts_with("Data:"))
        })
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// A WebDriver library error is what the escape hatches (`Element::as_webdriver_element`,
/// `BrowserSession::webdriver`) return, so `?` on their results gives this crate's error.
///
/// The driver's `invalid session id` is [`BrowserDisconnected`](ErrorKind::BrowserDisconnected)
/// and its `invalid selector` is [`InvalidSelector`](ErrorKind::InvalidSelector); every
/// other answer is [`WebDriver`](ErrorKind::WebDriver) with its [`DriverErrorKind`].
#[cfg(feature = "webdriver")]
impl From<WebDriverError> for SeleniumBaseError {
    fn from(error: WebDriverError) -> Self {
        match error.as_inner() {
            WebDriverErrorInner::InvalidSessionId(_) => ErrorKind::BrowserDisconnected {
                reason: summary(&error.to_string()),
            }
            .into(),
            WebDriverErrorInner::InvalidSelector(_) => {
                ErrorKind::InvalidSelector(summary(&error.to_string())).into()
            }
            _ => ErrorKind::WebDriver(DriverError::of(error)).into(),
        }
    }
}

#[cfg(feature = "webdriver")]
impl From<thirtyfour::bidi::BidiError> for SeleniumBaseError {
    fn from(error: thirtyfour::bidi::BidiError) -> Self {
        Self::from(WebDriverError::from(error))
    }
}

impl SeleniumBaseError {
    /// The `{:?}` form: the message, then the hint on its own line. With `on`
    /// set the message, the `hint:` label and the hint text each get a style;
    /// without it the text carries no escape sequence.
    fn write_plain_or_styled(&self, out: &mut impl std::fmt::Write, on: bool) -> std::fmt::Result {
        use crate::common::color::palette;
        palette::ERROR.write(out, self, on)?;
        if let Some(hint) = self.hint() {
            out.write_char('\n')?;
            palette::WARNING.write(out, "hint:", on)?;
            out.write_char(' ')?;
            palette::DIM.write(out, hint, on)?;
        }
        #[cfg(feature = "error-backtrace")]
        if let Some(backtrace) = self.backtrace() {
            out.write_char('\n')?;
            out.write_str(&crate::common::color::format_backtrace(
                &backtrace.to_string(),
                on,
            ))?;
        }
        Ok(())
    }

    /// The `{:?}` text with colour forced on or off, for tests.
    #[cfg(test)]
    fn debug_with_color(&self, on: bool) -> String {
        let mut text = String::new();
        let _ = self.write_plain_or_styled(&mut text, on);
        text
    }

    /// Formats this error as a multi-line console diagnostic with a status
    /// header, sanitized message, distinct source chain links, and recovery
    /// hint.
    ///
    /// Pass `color = true` for ANSI styling or `color = false` for plain text
    /// without escape sequences. All dynamic text passes through
    /// [`crate::common::color::sanitize`] first so untrusted page or driver
    /// data cannot inject terminal control sequences.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::SeleniumBaseError;
    ///
    /// let err = SeleniumBaseError::wait_timeout("visible #save", None);
    /// let plain = err.format_pretty(false);
    /// assert!(plain.starts_with("[FAIL] sbrs::wait_timeout [RETRY]\n"));
    /// assert!(plain.contains("  x wait timeout: visible #save\n"));
    /// assert!(plain.contains("  hint: "));
    /// ```
    #[must_use]
    pub fn format_pretty(&self, color: bool) -> String {
        use std::error::Error as _;
        use std::fmt::Write as _;

        use crate::common::color::{Color, Style, palette, sanitize};

        let (badge, badge_style) = match self.remediation() {
            ErrorRemediation::Retry => ("[RETRY]", palette::WARNING),
            ErrorRemediation::RestartSession => ("[RESTART SESSION]", palette::ERROR),
            ErrorRemediation::SolveChallenge => ("[SOLVE CHALLENGE]", palette::STEP),
            ErrorRemediation::FixInput => ("[FIX INPUT]", palette::BANNER_LABEL),
            ErrorRemediation::Terminal => ("[TERMINAL]", palette::ERROR),
        };
        let cause_style = Style::PLAIN.fg(Color::Yellow);

        let message = sanitize(&self.to_string());
        let mut out = String::with_capacity(message.len() + 160);
        let _ = write!(
            out,
            "{} {} {}\n  {}",
            palette::ERROR.paint("[FAIL]", color),
            palette::BANNER_LABEL.paint(format!("sbrs::{}", self.category()), color),
            badge_style.paint(badge, color),
            palette::ERROR.paint(format!("x {message}"), color),
        );

        let mut seen = vec![message];
        let mut current = self.source();
        for _ in 0..16 {
            let Some(source) = current else {
                break;
            };
            let cause_text = sanitize(&source.to_string());
            let duplicate = cause_text.is_empty()
                || seen
                    .iter()
                    .any(|prev| prev == &cause_text || prev.ends_with(&format!(": {cause_text}")));
            if !duplicate {
                let _ = write!(
                    out,
                    "\n  {} {}",
                    palette::DIM.paint("-> caused by:", color),
                    cause_style.paint(&cause_text, color),
                );
                seen.push(cause_text);
            }
            current = source.source();
        }

        if let Some(hint) = self.hint() {
            let clean_hint = sanitize(&hint);
            let _ = write!(
                out,
                "\n  {} {}",
                palette::WARNING.paint("hint:", color),
                palette::PATH.paint(&clean_hint, color),
            );
        }

        #[cfg(feature = "error-backtrace")]
        if let Some(backtrace) = self.backtrace() {
            out.push('\n');
            out.push_str(&crate::common::color::format_backtrace(
                &backtrace.to_string(),
                color,
            ));
        }

        out
    }

    /// Formats this error with [`Self::format_pretty`], enabling ANSI color
    /// only when standard error allows color (`stderr_color()`).
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::SeleniumBaseError;
    ///
    /// let err = SeleniumBaseError::session_not_started();
    /// let rendered = err.pretty();
    /// assert!(rendered.contains("sbrs::session_not_started"));
    /// assert!(rendered.contains("[RESTART SESSION]"));
    /// ```
    #[must_use]
    pub fn pretty(&self) -> String {
        self.format_pretty(crate::common::color::stderr_color())
    }
}

/// `{:?}` prints what `{}` prints and, on the next line, the hint, so a `main`
/// that returns `Result<(), SeleniumBaseError>` fails with a message a person
/// can act on rather than a dump of the variant's fields. `{:#?}` keeps a
/// structured form (category, message, hint, exit status and whether the
/// condition is transient) for logs and test output.
impl std::fmt::Debug for SeleniumBaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hint = self.hint();
        if f.alternate() {
            return f
                .debug_struct("SeleniumBaseError")
                .field("category", &self.category())
                .field("message", &self.to_string())
                .field("hint", &hint)
                .field("exit_code", &self.exit_code())
                .field("transient", &self.is_transient())
                .finish();
        }

        // Unit tests print plain even on a terminal; `debug_with_color` forces either.
        self.write_plain_or_styled(f, !cfg!(test) && crate::common::color::stderr_color())
    }
}

#[cfg(feature = "plugins")]
impl From<seleniumbase_rs_plugin::PluginError> for SeleniumBaseError {
    fn from(error: seleniumbase_rs_plugin::PluginError) -> Self {
        use seleniumbase_rs_plugin::PluginError;
        let plugin = match &error {
            PluginError::DuplicateName(name) | PluginError::Undeclared(name) => name.clone(),
            PluginError::MissingDependency { plugin, .. }
            | PluginError::Requirement { plugin, .. }
            | PluginError::Hook { plugin, .. }
            | PluginError::Unsupported { plugin, .. }
            | PluginError::Capability { plugin, .. } => plugin.clone(),
            // A navigation a plugin cancelled, a hook that panicked, and a
            // handle used inside the hook it would run again.
            PluginError::NavigationCancelled { plugin, .. }
            | PluginError::Panicked { plugin, .. }
            | PluginError::Reentrant { plugin, .. } => plugin.clone(),

            // The plugin that declares the conflict.
            PluginError::Conflict { a, .. } => a.clone(),
            // The plugin that tried to change what another one sealed.
            PluginError::Sealed { b, .. } => b.clone(),
            // A cycle, a wrong option and a failure with a message name no
            // single plugin. The enum is non-exhaustive, so a variant the API
            // adds later falls here too, with its message and no name.
            _ => String::new(),
        };
        let reason = error.to_string();
        Self::new(ErrorKind::Plugin { plugin, reason }, error)
    }
}

#[cfg(feature = "turso")]
impl From<turso::Error> for SeleniumBaseError {
    fn from(error: turso::Error) -> Self {
        let message = error.to_string();
        Self::new(ErrorKind::Database(message), error)
    }
}
impl SeleniumBaseError {
    // ------------------------------------------------------------------
    // Constructors
    // ------------------------------------------------------------------

    /// An error of `kind` caused by `source`, which
    /// [`Error::source`](std::error::Error::source) then returns.
    ///
    /// For a call that failed with another error, where this crate says what the failure
    /// means: `{}` prints the kind's message, and the cause stays for whoever walks the chain.
    /// `SeleniumBaseError::from(kind)`, or `kind.into()`, makes an error
    /// without a cause.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::{ErrorKind, SeleniumBaseError};
    ///
    /// let io = std::io::Error::other("disk full");
    /// let error = SeleniumBaseError::new(ErrorKind::Database("could not save".to_owned()), io);
    ///
    /// assert_eq!(error.to_string(), "database error: could not save");
    /// let cause = std::error::Error::source(&error).expect("the cause is kept");
    /// assert_eq!(cause.to_string(), "disk full");
    /// ```
    #[must_use]
    pub fn new<E>(kind: ErrorKind, source: E) -> Self
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        Self {
            kind: Box::new(kind),
            source: Some(Box::new(source)),
            #[cfg(feature = "error-backtrace")]
            backtrace: capture_backtrace(),
        }
    }

    /// Returns the captured backtrace when the `error-backtrace` feature is
    /// enabled and `RUST_BACKTRACE` was active when this error was created.
    #[cfg(feature = "error-backtrace")]
    #[must_use]
    pub fn backtrace(&self) -> Option<&std::backtrace::Backtrace> {
        self.backtrace.as_deref()
    }

    /// What went wrong.
    ///
    /// An error made by [`ResultExt::sb_context`] is [`ErrorKind::Context`];
    /// [`category`](Self::category), [`exit_code`](Self::exit_code), [`hint`](Self::hint) and
    /// the `is_*` predicates look through it to a cause that is a `SeleniumBaseError`.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::{ErrorKind, SeleniumBaseError};
    ///
    /// let error = SeleniumBaseError::element_not_found("#buy");
    /// assert!(matches!(
    ///     error.kind(),
    ///     ErrorKind::ElementNotFound { selector, .. } if selector == "#buy"
    /// ));
    /// ```
    #[must_use]
    pub fn kind(&self) -> &ErrorKind {
        &self.kind
    }

    /// The kind, without the source: for a `match` that takes the kind's fields by value.
    #[must_use]
    pub fn into_kind(self) -> ErrorKind {
        *self.kind
    }

    /// The cause of an [`ErrorKind::Context`], when that cause is a `SeleniumBaseError`.
    fn context_cause(&self) -> Option<&Self> {
        match *self.kind {
            ErrorKind::Context { .. } => self.source.as_deref()?.downcast_ref::<Self>(),
            _ => None,
        }
    }

    /// The error the predicates and the advice read: this one, or the innermost
    /// `SeleniumBaseError` that a chain of [`ErrorKind::Context`] wraps.
    fn innermost(&self) -> &Self {
        let mut error = self;
        while let Some(cause) = error.context_cause() {
            error = cause;
        }
        error
    }

    // ------------------------------------------------------------------
    // Constructors of one kind each
    // ------------------------------------------------------------------

    /// Construct an invalid-selector error: the selector string is malformed.
    pub fn invalid_selector(reason: impl Into<String>) -> Self {
        ErrorKind::InvalidSelector(reason.into()).into()
    }

    /// Construct a no-session error: an operation needed a browser that was not started.
    #[must_use]
    pub fn session_not_started() -> Self {
        ErrorKind::SessionNotStarted.into()
    }

    /// Construct a database error with no driver error behind it.
    pub fn database(reason: impl Into<String>) -> Self {
        ErrorKind::Database(reason.into()).into()
    }

    /// Construct a not-found error from a selector string.
    pub fn element_not_found(selector: impl Into<String>) -> Self {
        let selector = selector.into();
        ErrorKind::ElementNotFound {
            strategy: guess_strategy(&selector).to_owned(),
            selector,
        }
        .into()
    }

    /// Construct a not-interactable error.
    pub fn element_not_interactable(
        selector: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        ErrorKind::ElementNotInteractable {
            selector: selector.into(),
            reason: reason.into(),
        }
        .into()
    }

    /// Construct a stale element error.
    pub fn stale_element(selector: impl Into<String>) -> Self {
        ErrorKind::StaleElement {
            selector: selector.into(),
        }
        .into()
    }

    /// Construct a strict-mode violation: `selector` matched `count` elements.
    pub fn strict_mode_violation(selector: impl Into<String>, count: usize) -> Self {
        ErrorKind::StrictModeViolation {
            selector: selector.into(),
            count,
        }
        .into()
    }

    /// Construct a wait-timeout error.
    pub fn wait_timeout(operation: impl Into<String>, duration: Option<Duration>) -> Self {
        let op = operation.into();
        match duration {
            Some(d) => ErrorKind::WaitTimeout(format!("{} (after {}ms)", op, d.as_millis())).into(),
            None => ErrorKind::WaitTimeout(op).into(),
        }
    }

    /// Construct a browser launch error.
    pub fn browser_launch(binary: impl Into<String>, reason: impl Into<String>) -> Self {
        ErrorKind::BrowserLaunch {
            binary: binary.into(),
            reason: reason.into(),
        }
        .into()
    }

    /// Construct a browser disconnected error.
    pub fn browser_disconnected(reason: impl Into<String>) -> Self {
        ErrorKind::BrowserDisconnected {
            reason: reason.into(),
        }
        .into()
    }

    /// Construct a navigation error.
    pub fn navigation(url: impl Into<String>, reason: impl Into<String>) -> Self {
        ErrorKind::Navigation {
            url: url.into(),
            reason: reason.into(),
        }
        .into()
    }

    /// Construct a patcher error for a binary path.
    pub fn patcher(path: impl Into<String>, reason: impl Into<String>) -> Self {
        ErrorKind::Patcher {
            path: path.into(),
            reason: reason.into(),
        }
        .into()
    }

    /// Construct a stealth operation error.
    pub fn stealth(reason: impl Into<String>) -> Self {
        ErrorKind::Stealth {
            reason: reason.into(),
        }
        .into()
    }

    /// Construct a network error.
    pub fn network(url: impl Into<String>, status: u16, reason: impl Into<String>) -> Self {
        ErrorKind::Network {
            url: url.into(),
            status,
            reason: reason.into(),
        }
        .into()
    }

    /// Construct a download error.
    pub fn download(url: impl Into<String>, reason: impl Into<String>) -> Self {
        ErrorKind::Download {
            url: url.into(),
            reason: reason.into(),
        }
        .into()
    }

    /// Construct a parse error.
    pub fn parse(input: impl Into<String>, expected: impl Into<String>) -> Self {
        ErrorKind::Parse {
            input: input.into(),
            expected: expected.into(),
        }
        .into()
    }

    /// Construct a screenshot error.
    pub fn screenshot(reason: impl Into<String>) -> Self {
        ErrorKind::Screenshot(reason.into()).into()
    }

    /// Construct a PDF error.
    pub fn pdf(reason: impl Into<String>) -> Self {
        ErrorKind::Pdf(reason.into()).into()
    }

    /// Construct an authentication error.
    pub fn authentication(reason: impl Into<String>) -> Self {
        ErrorKind::Authentication(reason.into()).into()
    }

    /// Construct an MCP tool error.
    pub fn mcp(tool: impl Into<String>, reason: impl Into<String>) -> Self {
        ErrorKind::Mcp {
            tool: tool.into(),
            reason: reason.into(),
        }
        .into()
    }

    /// Construct a Python migration error.
    pub fn python_migration(reason: impl Into<String>) -> Self {
        ErrorKind::PythonMigration(reason.into()).into()
    }

    /// Construct a test-lifecycle error.
    pub fn test_lifecycle(reason: impl Into<String>) -> Self {
        ErrorKind::TestLifecycle(reason.into()).into()
    }

    /// Construct an invalid-config error.
    pub fn invalid_config(reason: impl Into<String>) -> Self {
        ErrorKind::InvalidConfig(reason.into()).into()
    }

    /// Construct an assertion-failed error.
    pub fn assertion_failed(reason: impl Into<String>) -> Self {
        ErrorKind::AssertionFailed(reason.into()).into()
    }

    /// Construct an unsupported-operation error.
    pub fn unsupported(reason: impl Into<String>) -> Self {
        ErrorKind::Unsupported(reason.into()).into()
    }

    /// Construct a CDP driver error.
    pub fn cdp_driver(reason: impl Into<String>) -> Self {
        ErrorKind::CdpDriver(reason.into()).into()
    }

    /// Construct a plugin error for the plugin named `plugin` (empty when
    /// unknown). This value has no [`Error::source`](std::error::Error::source).
    /// A conversion from a plugin error keeps that error as the source.
    pub fn plugin(plugin: impl Into<String>, reason: impl Into<String>) -> Self {
        ErrorKind::Plugin {
            plugin: plugin.into(),
            reason: reason.into(),
        }
        .into()
    }

    /// Construct a Playwright error.
    pub fn playwright(reason: impl Into<String>) -> Self {
        ErrorKind::Playwright(reason.into()).into()
    }

    /// Construct a GUI error.
    pub fn gui(reason: impl Into<String>) -> Self {
        ErrorKind::Gui(reason.into()).into()
    }

    /// Construct a CAPTCHA error: `captcha` was pressed `attempts` times and
    /// the page never showed it cleared, for `reason`.
    pub fn captcha(captcha: impl Into<String>, attempts: u32, reason: impl Into<String>) -> Self {
        ErrorKind::Captcha {
            captcha: captcha.into(),
            attempts,
            reason: reason.into(),
        }
        .into()
    }

    // ------------------------------------------------------------------
    // Inspection helpers
    // ------------------------------------------------------------------

    /// Returns true if this error represents a recoverable transient condition.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        self.innermost().kind.is_transient()
    }

    /// Returns true if the error is an element-related failure.
    #[must_use]
    pub fn is_element_error(&self) -> bool {
        self.innermost().kind.is_element_error()
    }

    /// What recovery action a caller, retry loop, or plugin should take for this error.
    ///
    /// Unwraps any [`ErrorKind::Context`] chain to classify the root failure.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::{ErrorRemediation, SeleniumBaseError};
    ///
    /// assert_eq!(
    ///     SeleniumBaseError::wait_timeout("visible #save", None).remediation(),
    ///     ErrorRemediation::Retry,
    /// );
    /// assert_eq!(
    ///     SeleniumBaseError::session_not_started().remediation(),
    ///     ErrorRemediation::RestartSession,
    /// );
    /// assert_eq!(
    ///     SeleniumBaseError::invalid_selector("[").remediation(),
    ///     ErrorRemediation::FixInput,
    /// );
    /// ```
    #[must_use]
    pub fn remediation(&self) -> ErrorRemediation {
        self.innermost().kind.remediation()
    }

    /// This error, with the driver's `no such element` answer turned into
    /// [`ElementNotFound`](ErrorKind::ElementNotFound) naming `selector`.
    ///
    /// The driver's answer cannot say what was looked for; the calls that know it use this.
    /// Any other error is returned as it is.
    #[cfg(feature = "webdriver")]
    pub(crate) fn naming_selector(self, selector: &str) -> Self {
        let found_nothing = matches!(
            &*self.kind,
            ErrorKind::WebDriver(error) if error.kind() == DriverErrorKind::ElementNotFound
        );
        if found_nothing {
            Self::element_not_found(selector)
        } else {
            self
        }
    }

    /// Returns a short, stable category tag for metrics / dashboards.
    #[must_use]
    pub fn category(&self) -> &'static str {
        self.innermost().kind.category()
    }

    /// Emit a structured `tracing::error!` event for this error, including
    /// category and hint when available.
    pub fn log(&self) {
        let hint = self.hint().unwrap_or_default();
        tracing::error!(
            error.category = self.category(),
            error.transient = self.is_transient(),
            error.hint = %hint,
            "{}",
            self
        );
    }

    /// Like `log`, but include an extra operation context string.
    pub fn log_in_context(&self, operation: impl AsRef<str>) {
        let op = operation.as_ref();
        let hint = self.hint().unwrap_or_default();
        tracing::error!(
            operation = op,
            error.category = self.category(),
            error.transient = self.is_transient(),
            error.hint = %hint,
            "{}: {}",
            op,
            self
        );
    }

    /// The process exit status that `sbrs` uses for this error, by category.
    ///
    /// | Code | Meaning | Categories |
    /// |---|---|---|
    /// | 1 | a check or a test failed | `assertion_failed`, `test_lifecycle` |
    /// | 2 | the input was wrong | `invalid_config`, `invalid_selector`, `parse`, `json`, `unsupported`, `python_migration`, `context` |
    /// | 3 | an element could not be used | `element_not_found`, `element_not_interactable`, `stale_element`, `strict_mode_violation`, `wait_timeout` |
    /// | 4 | the browser or its driver failed | `browser_launch`, `browser_disconnected`, `session_not_started`, `webdriver`, `cdp_driver`, `playwright`, `patcher`, `stealth`, `gui`, `screenshot`, `pdf`, `plugin` |
    /// | 5 | the network or a site failed | `navigation`, `network`, `download`, `authentication`, `captcha` |
    /// | 6 | a local file or database failed | `io`, `database` |
    /// | 7 | the MCP server failed | `mcp` |
    ///
    /// Code 2 is also what the argument parser uses for a mistyped option, so
    /// "fix what you typed" is one number either way. A `Context` whose cause is a
    /// `SeleniumBaseError` uses that cause's code. Any other cause is code 2.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::SeleniumBaseError;
    ///
    /// assert_eq!(SeleniumBaseError::element_not_found("#buy").exit_code(), 3);
    /// assert_eq!(SeleniumBaseError::invalid_config("bad").exit_code(), 2);
    /// ```
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        self.innermost().kind.exit_code()
    }

    /// The likely cause of this error and how to fix it, in a sentence or two.
    ///
    /// Every error has one; the `Option` is kept so that existing callers that
    /// match on it keep compiling. Element errors name the selector and the
    /// strategy it was read as, and point out a likely typo in it, such as
    /// `lnk=Home` for `link=Home` or an XPath expression that does not start
    /// with `//`.
    ///
    /// # Examples
    ///
    /// ```
    /// use seleniumbase_rs::SeleniumBaseError;
    ///
    /// let hint = SeleniumBaseError::element_not_found("lnk=Home").hint().unwrap();
    /// assert!(hint.contains("link="), "{hint}");
    /// ```
    #[must_use]
    pub fn hint(&self) -> Option<String> {
        Some(self.innermost().kind.hint())
    }
}

/// Recommended recovery strategy for a [`SeleniumBaseError`].
///
/// Returned by [`SeleniumBaseError::remediation`] and [`ErrorKind::remediation`]
/// so retry layers, browser plugins, and downstream orchestrators share one
/// consistent classification instead of matching on ad-hoc error strings.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[non_exhaustive]
pub enum ErrorRemediation {
    /// Transient failure (timeout, network/download/navigation hiccup, stale or
    /// temporarily uninteractable element): safe to retry with backoff or re-find.
    Retry,
    /// The browser session is absent or crashed: launch or reconnect a fresh session.
    RestartSession,
    /// A bot-protection CAPTCHA blocked progress: solve the challenge before retrying.
    SolveChallenge,
    /// Caller-provided input (config, selector, JSON, argument, unsupported mode,
    /// or non-unique strict locator) is invalid: retrying cannot fix it.
    FixInput,
    /// Terminal or domain-specific failure (assertion failed, auth failure, missing
    /// element after wait, I/O, database, plugin, or driver protocol failure).
    Terminal,
}

impl ErrorRemediation {
    /// Stable lowercase identifier for logs and metrics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Retry => "retry",
            Self::RestartSession => "restart_session",
            Self::SolveChallenge => "solve_challenge",
            Self::FixInput => "fix_input",
            Self::Terminal => "terminal",
        }
    }

    /// Whether retrying the same step directly (with backoff) is expected to help.
    #[must_use]
    pub const fn is_retryable(self) -> bool {
        matches!(self, Self::Retry)
    }
}

impl std::fmt::Display for ErrorRemediation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the predicates and the advice of [`SeleniumBaseError`] say for one kind. The error's
/// methods call these on the kind of the innermost error a context chain wraps, so a
/// [`Context`](Self::Context) answers for itself only when its cause is not one of ours.
impl ErrorKind {
    /// Recommended recovery strategy for this error kind; see
    /// [`SeleniumBaseError::remediation`].
    #[must_use]
    pub fn remediation(&self) -> ErrorRemediation {
        match self {
            Self::StaleElement { .. }
            | Self::ElementNotInteractable { .. }
            | Self::WaitTimeout(_)
            | Self::Navigation { .. }
            | Self::Network { .. }
            | Self::Download { .. } => ErrorRemediation::Retry,
            Self::BrowserDisconnected { .. } | Self::SessionNotStarted => {
                ErrorRemediation::RestartSession
            }
            Self::Captcha { .. } => ErrorRemediation::SolveChallenge,
            Self::InvalidSelector(_)
            | Self::StrictModeViolation { .. }
            | Self::InvalidConfig(_)
            | Self::Parse { .. }
            | Self::Json(_)
            | Self::Unsupported(_)
            | Self::PythonMigration(_) => ErrorRemediation::FixInput,
            Self::WebDriver(driver) => match driver.kind() {
                DriverErrorKind::StaleElement
                | DriverErrorKind::ElementNotInteractable
                | DriverErrorKind::TimedOut
                | DriverErrorKind::Unreachable => ErrorRemediation::Retry,
                DriverErrorKind::BrowserLaunch => ErrorRemediation::RestartSession,
                DriverErrorKind::InvalidArgument => ErrorRemediation::FixInput,
                _ => ErrorRemediation::Terminal,
            },
            Self::ElementNotFound { .. }
            | Self::BrowserLaunch { .. }
            | Self::CdpDriver(_)
            | Self::Playwright(_)
            | Self::Patcher { .. }
            | Self::Stealth { .. }
            | Self::Io(_)
            | Self::AssertionFailed(_)
            | Self::Gui(_)
            | Self::Screenshot(_)
            | Self::Pdf(_)
            | Self::Authentication(_)
            | Self::Mcp { .. }
            | Self::TestLifecycle(_)
            | Self::Database(_)
            | Self::Plugin { .. }
            | Self::Context { .. } => ErrorRemediation::Terminal,
        }
    }

    /// Whether a retry may succeed: [`SeleniumBaseError::is_transient`].
    fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::BrowserDisconnected { .. }
                | Self::Network { .. }
                | Self::Download { .. }
                | Self::WaitTimeout(_)
        )
    }

    /// Whether an element could not be found or used: [`SeleniumBaseError::is_element_error`].
    fn is_element_error(&self) -> bool {
        matches!(
            self,
            Self::ElementNotFound { .. }
                | Self::ElementNotInteractable { .. }
                | Self::StaleElement { .. }
                | Self::StrictModeViolation { .. }
                | Self::InvalidSelector(_)
        )
    }

    /// The stable tag of [`SeleniumBaseError::category`].
    fn category(&self) -> &'static str {
        match self {
            Self::ElementNotFound { .. } => "element_not_found",
            Self::ElementNotInteractable { .. } => "element_not_interactable",
            Self::StaleElement { .. } => "stale_element",
            Self::StrictModeViolation { .. } => "strict_mode_violation",
            Self::InvalidSelector(_) => "invalid_selector",
            Self::WaitTimeout(_) => "wait_timeout",
            Self::BrowserLaunch { .. } => "browser_launch",
            Self::BrowserDisconnected { .. } => "browser_disconnected",
            Self::SessionNotStarted => "session_not_started",
            Self::Navigation { .. } => "navigation",
            Self::WebDriver(_) => "webdriver",
            Self::CdpDriver(_) => "cdp_driver",
            Self::Playwright(_) => "playwright",
            Self::Patcher { .. } => "patcher",
            Self::Stealth { .. } => "stealth",
            Self::Network { .. } => "network",
            Self::Download { .. } => "download",
            Self::Io(_) => "io",
            Self::Json(_) => "json",
            Self::Parse { .. } => "parse",
            Self::InvalidConfig(_) => "invalid_config",
            Self::AssertionFailed(_) => "assertion_failed",
            Self::Unsupported(_) => "unsupported",
            Self::Gui(_) => "gui",
            Self::Captcha { .. } => "captcha",
            Self::Screenshot(_) => "screenshot",
            Self::Pdf(_) => "pdf",
            Self::Authentication(_) => "authentication",
            Self::Mcp { .. } => "mcp",
            Self::PythonMigration(_) => "python_migration",
            Self::TestLifecycle(_) => "test_lifecycle",
            Self::Database(_) => "database",
            Self::Plugin { .. } => "plugin",
            Self::Context { .. } => "context",
        }
    }

    /// The process exit status of [`SeleniumBaseError::exit_code`].
    fn exit_code(&self) -> u8 {
        match self {
            Self::AssertionFailed(_) | Self::TestLifecycle(_) => 1,
            Self::InvalidConfig(_)
            | Self::InvalidSelector(_)
            | Self::Parse { .. }
            | Self::Json(_)
            | Self::Unsupported(_)
            | Self::PythonMigration(_)
            | Self::Context { .. } => 2,
            Self::ElementNotFound { .. }
            | Self::ElementNotInteractable { .. }
            | Self::StaleElement { .. }
            | Self::StrictModeViolation { .. }
            | Self::WaitTimeout(_) => 3,
            Self::BrowserLaunch { .. }
            | Self::BrowserDisconnected { .. }
            | Self::SessionNotStarted
            | Self::WebDriver(_)
            | Self::CdpDriver(_)
            | Self::Playwright(_)
            | Self::Patcher { .. }
            | Self::Stealth { .. }
            | Self::Gui(_)
            | Self::Screenshot(_)
            | Self::Pdf(_)
            | Self::Plugin { .. } => 4,
            Self::Navigation { .. }
            | Self::Network { .. }
            | Self::Download { .. }
            | Self::Captcha { .. }
            | Self::Authentication(_) => 5,
            Self::Io(_) | Self::Database(_) => 6,
            Self::Mcp { .. } => 7,
        }
    }

    /// The advice of [`SeleniumBaseError::hint`].
    fn hint(&self) -> String {
        match self {
                Self::ElementNotFound { selector, strategy } => {
                    let mut hint = format!(
                        "Nothing on the page matched the {strategy} `{selector}` in time. The page \
                         may still be loading, the element may be inside an iframe or a shadow root, \
                         or the selector may be wrong: wait for the element, check the selector in \
                         the browser's developer tools, and prefer a stable attribute such as an id \
                         or data-testid."
                    );
                    if let Some(advice) = selector_advice(selector) {
                        hint.push(' ');
                        hint.push_str(&advice);
                    }
                    hint
                }
                Self::ElementNotInteractable { selector, reason } => format!(
                    "`{selector}` was found but could not be used ({reason}). It is usually hidden, \
                     disabled, covered by another element such as a banner or a dialog, or outside \
                     the window: wait for it to be visible and enabled, scroll it into view, or \
                     close what covers it."
                ),
                Self::StaleElement { selector } => format!(
                    "The page changed between finding `{selector}` and using it, so the old \
                     reference points at nothing. Find the element again right before acting on it."
                ),
                Self::StrictModeViolation { selector, count } => format!(
                    "`{selector}` matched {count} elements, and a strict locator acts only on one. \
                     Make the selector more specific, search inside a container with a nested \
                     locator, or pick one with .first(), .last() or .nth(i)."
                ),
                Self::InvalidSelector(detail) => {
                    let mut hint = "The selector is not valid syntax. Check its brackets and quotes, \
                                    start XPath with // or (, and write CSS such as #id, .class or \
                                    [name=\"q\"]."
                        .to_owned();
                    if let Some(advice) = selector_advice(detail) {
                        hint.push(' ');
                        hint.push_str(&advice);
                    }
                    hint
                }
                Self::WaitTimeout(operation) => format!(
                    "The condition was still not met when the time ran out ({operation}). The page \
                     may be slower than expected, or the condition may never hold: raise the \
                     timeout, or check the condition by hand on the page."
                ),
                Self::BrowserLaunch { binary, .. } => format!(
                    "The browser at '{binary}' could not be started. It may be missing or not \
                     executable, or another browser may be using the same profile: run `sbrs \
                     doctor`, install one with `sbrs install`, or set an explicit binary path in \
                     BrowserConfig."
                ),
                Self::BrowserDisconnected { .. } => "The browser crashed, was closed, or stopped \
                     answering. Start a new session; if it keeps happening, run it headed to watch \
                     it, and check free memory."
                    .to_owned(),
                Self::SessionNotStarted => "There is no browser to act on. Start one first \
                     (BaseCase::new, or start_browser in the MCP server), and do not use a session \
                     after quit()."
                    .to_owned(),
                Self::Navigation { url, .. } => format!(
                    "Check that '{url}' is spelled right and reachable from this machine, and that \
                     DNS, TLS certificates and any proxy settings are correct; open it in an \
                     ordinary browser to compare."
                ),
                Self::WebDriver(error) => driver_hint(error.kind()).to_owned(),
                Self::CdpDriver(message) => cdp_hint(message).to_owned(),
                Self::Playwright(_) => "The Playwright session failed. Check that its browser is \
                     installed and still running, and that the page was not closed, then retry."
                    .to_owned(),
                Self::Patcher { path, .. } => format!(
                    "Ensure '{path}' is a valid chromedriver binary and that you have write \
                     permissions."
                ),
                Self::Stealth { .. } => "A stealth setting could not be applied. Check that the \
                     fingerprint does not contradict itself (Fingerprint::validate, or \
                     validate_fingerprint in the MCP server) and that the browser is Chromium-based."
                    .to_owned(),
                Self::Network { status, url, .. } => network_hint(*status, url),
                Self::Download { url, .. } => format!(
                    "Verify the URL '{url}' returns a file and that the destination path is writable."
                ),
                Self::Io(error) => io_hint(error.kind()).to_owned(),
                Self::Json(error) => format!(
                    "Text that should be JSON is not valid JSON, or has the wrong shape (line {}, \
                     column {}). Check the file, argument or response it came from.",
                    error.line(),
                    error.column()
                ),
                Self::Parse { .. } => "Check where the value came from (an argument, a \
                     configuration file or an environment variable) and give it in the expected form."
                    .to_owned(),
                Self::InvalidConfig(_) => "Review the configuration values passed to the builder, \
                     the command line or the environment; `sbrs doctor` checks the browser setup."
                    .to_owned(),
                Self::AssertionFailed(_) => "The page did not match what the test expected. Compare \
                     the expected value with what the page shows now (a screenshot or the page \
                     source helps); if the page is still changing, wait for it before asserting."
                    .to_owned(),
                Self::Unsupported(_) => "This is not available with the current browser, engine or \
                     build features. DevTools features need a Chromium-based browser; other methods \
                     name the crate feature they need in their documentation."
                    .to_owned(),
                Self::Captcha {
                    captcha, attempts, ..
                } => format!(
                    "The {captcha} widget was found and pressed {attempts} time(s), but the page \
                     never showed it cleared. A harder challenge may have followed, the site may \
                     refuse this browser, or the press may have missed the box: watch a headed run, \
                     give SolveOptions more attempts or rounds or a longer verify_timeout, or finish the \
                     widget by hand."
                ),

                Self::Gui(_) => "Desktop input could not be sent. The program may lack the \
                     accessibility (input) permission, or there may be no display: grant the \
                     permission, or run where a display is available."
                    .to_owned(),
                Self::Screenshot(_) => "The browser could not capture the page. The window may be \
                     minimised or the tab closed: bring the window forward and retry, or capture \
                     one element instead of the whole page."
                    .to_owned(),
                Self::Pdf(_) => "The PDF could not be made or read. Printing a page needs a \
                     Chromium-based browser; reading one needs a valid file, and its password if it \
                     is encrypted."
                    .to_owned(),
                Self::Authentication(_) => {
                    "Check credentials, TOTP seed, and clock skew for MFA.".to_owned()
                }
                Self::Mcp { tool, .. } => {
                    format!("Inspect the MCP tool '{tool}' arguments and server logs.")
                }
                Self::PythonMigration(_) => "Part of the Python test has no Rust equivalent yet. \
                     Review the generated TODO comments and port those lines by hand; \
                     parity/api.toml lists what is supported."
                    .to_owned(),
                Self::TestLifecycle(_) => "The test, its browser start or its cleanup failed; read \
                     each message, starting with the test's own error, since a later failure is \
                     often a consequence of the first."
                    .to_owned(),
                Self::Database(_) => {
                    "The results or profile database could not be read or \
                     written. Check its path (--db or SB_REPORT_DB), that no other program holds it \
                     open, and the free disk space."
                        .to_owned()
                }
                Self::Plugin { plugin, .. } => plugin_hint(plugin),
                Self::Context { .. } => {
                    "Read the message for the step that failed, then the error after the colon."
                        .to_owned()
                },
            }
    }
}

/// The strategy a selector is looked up with, named for people.
///
/// The same rules as [`Selector::auto`](crate::utils::selectors::Selector::auto),
/// so the name in an error is the strategy that was really used.
fn guess_strategy(selector: &str) -> &'static str {
    use crate::utils::selectors::SelectorRef;
    match SelectorRef::auto(selector) {
        SelectorRef::LinkText(_) => "link text",
        SelectorRef::PartialLinkText(_) => "partial link text",
        SelectorRef::XPath(_) => "xpath",
        SelectorRef::Id(_) => "id",
        SelectorRef::Name(_) => "name",
        SelectorRef::TagName(_) => "tag name",
        SelectorRef::ClassName(_) => "class name",
        SelectorRef::Css(_) => "css selector",
    }
}

/// The selector prefixes a person may mean, for spotting a mistyped one.
const KNOWN_PREFIXES: [&str; 9] = [
    "link=",
    "link_text=",
    "text=",
    "partial_link_text=",
    "partial_link=",
    "partial_text=",
    "p_link_text=",
    "p_link=",
    "p_text=",
];

/// A likely mistake in `selector`, said as advice, if one is cheap to spot.
///
/// Only looks at the text: a mistyped strategy prefix, a prefix from another
/// tool (`css=`, `xpath=`, `id=`, `name=`), XPath without its leading `//`, an
/// empty selector, or unbalanced brackets and quotes.
pub(crate) fn selector_advice(selector: &str) -> Option<String> {
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        return Some("The selector is empty.".to_owned());
    }
    if let Some((prefix, rest)) = trimmed.split_once('=') {
        let is_word =
            !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_lowercase() || c == '_');
        let known = KNOWN_PREFIXES
            .iter()
            .any(|known| known.trim_end_matches('=') == prefix);
        if is_word && !known {
            match prefix {
                "css" => {
                    return Some(format!(
                        "Drop the `css=` prefix: a plain selector is read as CSS (`{rest}`)."
                    ));
                }
                "xpath" => {
                    return Some(format!(
                        "Drop the `xpath=` prefix: a selector starting with // is read as XPath \
                         (`{rest}`)."
                    ));
                }
                "id" => {
                    return Some(format!(
                        "`id=` is not a selector strategy here; write `#{rest}` instead."
                    ));
                }
                "name" => {
                    return Some(format!(
                        "`name=` is not a selector strategy here; write `[name=\"{rest}\"]` \
                         instead."
                    ));
                }
                _ => {}
            }
            let names = KNOWN_PREFIXES.map(|known| known.trim_end_matches('='));
            if let Some(closest) = closest_match(prefix, names) {
                return Some(format!("Did you mean `{closest}={rest}`?"));
            }
        }
    }
    use crate::utils::selectors::{SelectorRef, is_xpath_selector};
    // Link text is plain text: brackets and quotes in it mean nothing.
    if !matches!(
        SelectorRef::auto(trimmed),
        SelectorRef::Css(_) | SelectorRef::XPath(_)
    ) {
        return None;
    }
    let looks_like_xpath = trimmed.contains("[@") || trimmed.contains("text()");
    if looks_like_xpath && !is_xpath_selector(trimmed) {
        return Some(format!(
            "This looks like XPath, which must start with // to be read as XPath: `//{trimmed}`."
        ));
    }
    if !balanced(trimmed) {
        return Some("Its brackets, parentheses or quotes are not balanced.".to_owned());
    }
    None
}

/// Whether every bracket and parenthesis in `text` is closed, outside quotes,
/// and every quote is closed.
fn balanced(text: &str) -> bool {
    let mut open = Vec::new();
    let mut quote = None;
    for c in text.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '[' | '(') => open.push(c),
            (None, ']') if open.pop() != Some('[') => return false,
            (None, ')') if open.pop() != Some('(') => return false,
            _ => {}
        }
    }
    open.is_empty() && quote.is_none()
}

/// The candidate closest to `input`, if one is close enough to be a typo.
///
/// Compares without regard to case, by edit distance, and accepts about one
/// edit per three characters (at least one), so `lnik` finds `link` but
/// `open` does not find `close`. Ties go to the earlier candidate.
pub(crate) fn closest_match<'a>(
    input: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let wanted = input.to_lowercase();
    let limit = (wanted.chars().count().div_ceil(3)).max(1);
    candidates
        .into_iter()
        .filter(|candidate| *candidate != input)
        .map(|candidate| (edit_distance(&wanted, &candidate.to_lowercase()), candidate))
        .filter(|(distance, _)| *distance <= limit)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

/// The Levenshtein distance between `a` and `b`, in characters.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut current = Vec::with_capacity(b.len() + 1);
        current.push(i + 1);
        for (j, cb) in b.iter().enumerate() {
            let substitute = previous[j] + usize::from(ca != *cb);
            current.push(substitute.min(previous[j + 1] + 1).min(current[j] + 1));
        }
        previous = current;
    }
    previous[b.len()]
}

/// Advice for an [`ErrorKind::Plugin`], naming the plugin when known.
fn plugin_hint(plugin: &str) -> String {
    let who = if plugin.is_empty() {
        "A plugin".to_owned()
    } else {
        format!("The plugin `{plugin}`")
    };
    format!(
        "{who} stopped the browser or the tab, and plugins fail closed: a browser whose \
         plugins did not all run is not handed out. A missing plugin needs the crate that \
         provides it added to the PluginSet; a requirement needs the browser started the way \
         the plugin asks (with a window, launched rather than connected, Chromium); a \
         capability it needs but was not granted is granted by the program that builds the \
         set (PluginSet::with_trusted for a Critical one); one the engine cannot provide \
         needs the pure CDP engine, which supports them all; two plugins that conflict, or \
         that both seal a setting, cannot run together; a failed hook is a question for the \
         plugin's documentation or its author."
    )
}

/// Advice for a WebDriver failure, from the kind of failure the driver reported.
fn driver_hint(kind: DriverErrorKind) -> &'static str {
    match kind {
        DriverErrorKind::ElementNotFound => {
            "The driver found no element for the selector. Wait for it to appear, check the \
             selector, or switch into the iframe that holds it."
        }
        DriverErrorKind::StaleElement => {
            "The page changed after the element was found. Find it again right before using it."
        }
        DriverErrorKind::ElementNotInteractable => {
            "Another element covers the target, or it is hidden or disabled. Close the banner or \
             dialog in the way, scroll the target into view, or wait until it is enabled."
        }
        DriverErrorKind::FrameNotFound => {
            "There is no such iframe on the page, or not yet. Wait for it to load, check its id, \
             name or index, and switch back to the top page first when the frame is nested."
        }
        DriverErrorKind::WindowNotFound => {
            "That window or tab is closed, or was never open. List the open windows, switch to \
             one of them, and wait for a click that opens a new window to finish."
        }
        DriverErrorKind::AlertNotFound => {
            "No alert, confirm or prompt is open. Wait for the page to raise it before reading or \
             answering it, and check that nothing else already closed it."
        }
        DriverErrorKind::CookieNotFound => {
            "The page has no cookie of that name. Check that the cookie belongs to this page's \
             domain and path and that the page has loaded."
        }
        DriverErrorKind::ScriptFailed => {
            "A script threw an error in the page. The driver's message says which: check the \
             script for typos and that every element it uses is on the page."
        }
        DriverErrorKind::TimedOut => {
            "The browser did not answer in time. The page may be busy or hung: wait for it to \
             load, or raise the timeout."
        }
        DriverErrorKind::BrowserLaunch => {
            "The driver could not start the browser; a chromedriver whose version does not match \
             the browser is the usual cause. Run `sbrs doctor` to compare them and `sbrs install` \
             to fetch a matching driver."
        }
        DriverErrorKind::InvalidArgument => {
            "The driver refused an argument of the command: a URL without a scheme, a cookie for \
             another domain, or a value of the wrong type. Check what the call was given."
        }
        DriverErrorKind::Unreachable => {
            "The WebDriver server could not be reached, or it lost the browser. Check that the \
             driver is still running and the browser is open (`sbrs doctor`), then start a new \
             session."
        }
        DriverErrorKind::Other => {
            "The WebDriver server failed the command. Check that the browser is still open and \
             that the driver matches its version (`sbrs doctor`)."
        }
    }
}

/// Advice for a DevTools Protocol failure, from the words its message uses.
fn cdp_hint(message: &str) -> &'static str {
    if message.contains("context was destroyed") || message.contains("Cannot find context") {
        "The page navigated away while the command ran. Wait for the new page to load, then \
         retry."
    } else if message.contains("Target closed")
        || message.contains("No target")
        || message.contains("Session closed")
        || message.contains("No session")
    {
        "The tab was closed. Switch to a tab that is still open, or open a new one."
    } else if ["SyntaxError", "ReferenceError", "TypeError", "RangeError"]
        .iter()
        .any(|kind| message.contains(kind))
    {
        "The script threw in the page. Run it in the browser's developer-tools console to see \
         the line that fails."
    } else {
        "The browser rejected a DevTools command. The tab may have closed or navigated \
         meanwhile: check that it is still open, and retry once the page has loaded."
    }
}

/// Advice for an HTTP failure, by status.
fn network_hint(status: u16, url: &str) -> String {
    match status {
        500.. => format!(
            "Server error at {url}. Retry after a short delay or inspect the service status."
        ),
        401 | 403 => format!(
            "{url} refused the request ({status}): it needs credentials or a permission the \
             request did not carry. Log in first, or check the headers, cookies and API key."
        ),
        404 | 410 => format!("{url} does not exist ({status}). Check the address for a typo."),
        429 => format!(
            "{url} is rate limiting the requests (429). Slow down, and retry after the delay the \
             server asks for."
        ),
        _ => format!("Inspect the request to {url}; verify headers, auth, and rate limits."),
    }
}

/// Advice for an operating-system I/O failure, by its kind.
fn io_hint(kind: std::io::ErrorKind) -> &'static str {
    use std::io::ErrorKind;
    match kind {
        ErrorKind::NotFound => {
            "A file or directory that was needed does not exist. Check the path, and that it is \
             relative to the directory the program runs in."
        }
        ErrorKind::PermissionDenied => {
            "The operating system refused access. Check the file's permissions and that no other \
             program has it locked."
        }
        ErrorKind::AlreadyExists => {
            "A file is already there. Choose another name, or remove the old file first."
        }
        _ => "A read or write failed. Check the path, the free disk space and the permissions.",
    }
}

mod private {
    pub trait ResultTarget {}
    impl<T, E> ResultTarget for std::result::Result<T, E> {}
}

/// Extension trait for attaching context to `Result<T, E>` without losing the
/// original error source.
///
/// `E` is [`Error`](std::error::Error) + [`Send`] + [`Sync`] + `'static`, so the
/// cause can be stored and moved onto another task.
///
/// This trait is sealed and cannot be implemented for types outside `seleniumbase-rs`.
pub trait ResultExt<T, E>: private::ResultTarget + Sized {
    /// Map an error into an [`ErrorKind::Context`] error that keeps it as the cause.
    ///
    /// The message is `{context}: {error}`. [`Error::source`](std::error::Error::source)
    /// is the original error.
    ///
    /// # Errors
    ///
    /// Always wraps any `Err(error)` from `self` in [`ErrorKind::Context`].
    fn sb_context(self, context: impl Into<String>) -> Result<T>;
    /// Log any error with structured tracing fields and return the original
    /// error.
    fn log_err(self) -> Self;
}

impl<T, E> ResultExt<T, E> for std::result::Result<T, E>
where
    E: std::error::Error + Send + Sync + 'static,
{
    fn sb_context(self, context: impl Into<String>) -> Result<T> {
        self.map_err(|error| {
            SeleniumBaseError::new(
                ErrorKind::Context {
                    context: context.into(),
                },
                error,
            )
        })
    }

    fn log_err(self) -> Self {
        if let Err(ref e) = self {
            tracing::error!("{e}");
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn element_not_found_carries_strategy() {
        let err = SeleniumBaseError::element_not_found("//div[@id='x']");
        assert!(matches!(err.kind(), ErrorKind::ElementNotFound{
            selector,
            strategy,
        }
        if selector == "//div[@id='x']" && strategy == "xpath"));
    }

    #[test]
    fn wait_timeout_keeps_compat_shape() {
        let err = SeleniumBaseError::wait_timeout("visible //h1", Some(Duration::from_secs(5)));
        assert!(matches!(err.kind(), ErrorKind::WaitTimeout(_)));
        let msg = err.to_string();
        assert!(msg.contains("visible //h1"));
        assert!(msg.contains("5000"));
    }

    #[test]
    fn wait_timeout_without_duration() {
        let err = SeleniumBaseError::wait_timeout("ready", None);
        assert!(matches!(err.kind(), ErrorKind::WaitTimeout(_)));
    }

    #[test]
    fn transient_detection() {
        assert!(SeleniumBaseError::browser_disconnected("reset").is_transient());
        assert!(!SeleniumBaseError::invalid_config("bad").is_transient());
    }

    #[test]
    fn element_error_detection() {
        assert!(SeleniumBaseError::element_not_found("#x").is_element_error());
        assert!(!SeleniumBaseError::invalid_config("x".to_owned()).is_element_error());
    }

    #[test]
    fn category_is_stable() {
        assert_eq!(
            SeleniumBaseError::element_not_found("#x").category(),
            "element_not_found"
        );
    }

    #[test]
    fn hint_for_not_found() {
        let err = SeleniumBaseError::element_not_found("#missing");
        let hint = err.hint().unwrap();
        assert!(hint.contains("#missing"));
        assert!(hint.contains("css selector"));
    }

    /// The error `inner` becomes when `?` turns it into ours.
    #[cfg(feature = "webdriver")]
    fn driver_said(inner: WebDriverErrorInner) -> SeleniumBaseError {
        SeleniumBaseError::from(WebDriverError::from_inner(inner))
    }

    /// What the driver sends with an answer, as the WebDriver library holds it.
    #[cfg(feature = "webdriver")]
    fn info() -> thirtyfour::error::WebDriverErrorInfo {
        thirtyfour::error::WebDriverErrorInfo::new("the driver's words".to_owned())
    }

    /// The kind of the driver error that `error` is; panics with what it is instead.
    #[cfg(feature = "webdriver")]
    fn kind_of_driver_error(error: SeleniumBaseError) -> DriverErrorKind {
        match error.kind() {
            ErrorKind::WebDriver(driver) => driver.kind(),
            other => panic!("expected a WebDriver error, got {other:?}"),
        }
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn every_case_of_the_webdriver_librarys_error_is_told_by_its_kind() {
        use DriverErrorKind as Kind;
        use WebDriverErrorInner as Inner;
        let cases = [
            (Inner::NoSuchElement(info()), Kind::ElementNotFound),
            (Inner::StaleElementReference(info()), Kind::StaleElement),
            (
                Inner::ElementNotInteractable(info()),
                Kind::ElementNotInteractable,
            ),
            (
                Inner::ElementClickIntercepted(info()),
                Kind::ElementNotInteractable,
            ),
            (
                Inner::InvalidElementState(info()),
                Kind::ElementNotInteractable,
            ),
            (
                Inner::MoveTargetOutOfBounds(info()),
                Kind::ElementNotInteractable,
            ),
            (Inner::NoSuchFrame(info()), Kind::FrameNotFound),
            (Inner::NoSuchWindow(info()), Kind::WindowNotFound),
            (Inner::NoSuchAlert(info()), Kind::AlertNotFound),
            (Inner::NoSuchCookie(info()), Kind::CookieNotFound),
            (Inner::JavascriptError(info()), Kind::ScriptFailed),
            (Inner::Timeout("slow".to_owned()), Kind::TimedOut),
            (Inner::WebDriverTimeout(info()), Kind::TimedOut),
            (Inner::ScriptTimeout(info()), Kind::TimedOut),
            (Inner::SessionNotCreated(info()), Kind::BrowserLaunch),
            (Inner::InvalidArgument(info()), Kind::InvalidArgument),
            (
                Inner::InvalidUrl(url::Url::parse("not a url").unwrap_err()),
                Kind::InvalidArgument,
            ),
            (Inner::InvalidCookieDomain(info()), Kind::InvalidArgument),
            (Inner::UnableToSetCookie(info()), Kind::InvalidArgument),
            (
                Inner::RequestFailed("refused".to_owned()),
                Kind::Unreachable,
            ),
            (Inner::HttpError("502".to_owned()), Kind::Unreachable),
            (
                Inner::IoError(std::io::Error::other("disk")),
                Kind::Unreachable,
            ),
            (Inner::UnknownResponse(500, "?".to_owned()), Kind::Other),
            (Inner::NotInSpec(info()), Kind::Other),
            (Inner::ParseError("x".to_owned()), Kind::Other),
            (Inner::Json("x".to_owned()), Kind::Other),
            (Inner::InsecureCertificate(info()), Kind::Other),
            (Inner::NotFound("x".to_owned(), "y".to_owned()), Kind::Other),
        ];
        for (inner, kind) in cases {
            let said = format!("{inner:?}");
            assert_eq!(kind_of_driver_error(driver_said(inner)), kind, "{said}");
        }
        // A case of the library that the table does not name is `Other`.
        let fatal = SeleniumBaseError::from(WebDriverError::FatalError("boom".to_owned()));
        assert_eq!(kind_of_driver_error(fatal), Kind::Other);
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn an_invalid_session_id_is_a_browser_that_is_gone() {
        let error = driver_said(WebDriverErrorInner::InvalidSessionId(info()));
        assert!(
            matches!(error.kind(), ErrorKind::BrowserDisconnected{ reason }
            if reason.contains("the driver's words")),
            "{error:?}"
        );
        assert!(error.is_transient());
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn an_invalid_selector_is_the_selector_error() {
        let error = driver_said(WebDriverErrorInner::InvalidSelector(info()));
        assert!(
            matches!(error.kind(), ErrorKind::InvalidSelector(detail)
            if detail.contains("the driver's words")),
            "{error:?}"
        );
        assert_eq!(error.exit_code(), 2);
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn a_driver_error_keeps_the_drivers_words_and_the_error_that_carried_them() {
        let error = driver_said(WebDriverErrorInner::NoSuchAlert(info()));
        let ErrorKind::WebDriver(driver) = error.kind() else {
            panic!("expected a WebDriver error, got {error:?}");
        };

        assert!(driver.message().contains("the driver's words"));
        assert_eq!(
            error.to_string(),
            format!("webdriver command failed: {}", driver.message())
        );
        let source = std::error::Error::source(driver).expect("the carrying error is the source");
        assert!(source.downcast_ref::<WebDriverError>().is_some());
        // The category and the exit status are those of the variant.
        assert_eq!((error.category(), error.exit_code()), ("webdriver", 4));
        // An error made by hand has no WebDriver library error behind it.
        let by_hand = DriverError::new(DriverErrorKind::Other, "x");
        assert!(std::error::Error::source(&by_hand).is_none());
    }

    #[cfg(feature = "webdriver")]
    #[test]
    fn a_summary_is_one_line_without_the_stack_trace() {
        use thirtyfour::error::{WebDriverErrorInfo, WebDriverErrorValue};
        let info = WebDriverErrorInfo {
            status: 400,
            error: "element click intercepted".to_owned(),
            value: WebDriverErrorValue {
                message: "element click intercepted: other element would receive the click"
                    .to_owned(),
                error: None,
                stacktrace: Some("#0 0x1 first\n#1 0x2 second".to_owned()),
                data: None,
            },
        };
        let error = driver_said(WebDriverErrorInner::ElementClickIntercepted(info));
        let ErrorKind::WebDriver(driver) = error.into_kind() else {
            panic!("expected a WebDriver error");
        };

        let summary = driver.summary();

        assert!(
            summary.contains("other element would receive the click"),
            "{summary}"
        );
        assert!(
            !summary.contains("#0") && !summary.contains('\n'),
            "{summary}"
        );
        // The whole text stays the message.
        assert!(driver.message().contains("#0 0x1 first"));
    }

    #[test]
    fn every_kind_has_advice_of_its_own() {
        use DriverErrorKind as Kind;
        let kinds = [
            Kind::ElementNotFound,
            Kind::StaleElement,
            Kind::ElementNotInteractable,
            Kind::FrameNotFound,
            Kind::WindowNotFound,
            Kind::AlertNotFound,
            Kind::CookieNotFound,
            Kind::ScriptFailed,
            Kind::TimedOut,
            Kind::BrowserLaunch,
            Kind::InvalidArgument,
            Kind::Unreachable,
            Kind::Other,
        ];
        let mut seen = Vec::new();
        for kind in kinds {
            let error = SeleniumBaseError::from(ErrorKind::WebDriver(DriverError::new(
                kind,
                "the driver's words",
            )));
            let hint = error.hint().expect("every error has a hint");
            assert!(hint.len() > 40 && hint.ends_with('.'), "{kind:?}: {hint}");
            assert!(!seen.contains(&hint), "{kind:?} repeats advice: {hint}");
            seen.push(hint);
        }
    }

    /// One error of every kind, for checks that must hold for all of them.
    fn one_of_each() -> Vec<SeleniumBaseError> {
        vec![
            SeleniumBaseError::element_not_found("#x"),
            SeleniumBaseError::element_not_interactable("#x", "hidden"),
            SeleniumBaseError::stale_element("#x"),
            SeleniumBaseError::from(ErrorKind::InvalidSelector("p[".to_owned())),
            SeleniumBaseError::wait_timeout("visible #x", None),
            SeleniumBaseError::browser_launch("chrome", "missing"),
            SeleniumBaseError::browser_disconnected("reset"),
            SeleniumBaseError::session_not_started(),
            SeleniumBaseError::navigation("https://a.test", "dns"),
            SeleniumBaseError::from(ErrorKind::WebDriver(DriverError::new(
                DriverErrorKind::Other,
                "boom",
            ))),
            SeleniumBaseError::cdp_driver("boom"),
            SeleniumBaseError::playwright("boom"),
            SeleniumBaseError::patcher("chromedriver", "read only"),
            SeleniumBaseError::stealth("bad"),
            SeleniumBaseError::network("https://a.test", 404, "gone"),
            SeleniumBaseError::download("https://a.test/f", "gone"),
            SeleniumBaseError::from(std::io::Error::other("disk")),
            SeleniumBaseError::from(serde_json::from_str::<u8>("x").unwrap_err()),
            SeleniumBaseError::parse("x", "a number"),
            SeleniumBaseError::invalid_config("bad"),
            SeleniumBaseError::assertion_failed("bad"),
            SeleniumBaseError::unsupported("bad"),
            SeleniumBaseError::gui("bad"),
            SeleniumBaseError::screenshot("bad"),
            SeleniumBaseError::pdf("bad"),
            SeleniumBaseError::authentication("bad"),
            SeleniumBaseError::mcp("tool", "bad"),
            SeleniumBaseError::python_migration("bad"),
            SeleniumBaseError::test_lifecycle("bad"),
            SeleniumBaseError::database("bad".to_owned()),
            SeleniumBaseError::plugin("adblock", "bad"),
            SeleniumBaseError::plugin("", "bad"),
        ]
    }

    #[test]
    fn every_error_has_a_hint_that_says_more_than_its_message() {
        for error in one_of_each() {
            let hint = error.hint();
            let hint = hint.as_deref().unwrap_or_default();
            assert!(
                hint.len() > 40 && hint.ends_with(['.', '?']),
                "{}: {hint:?}",
                error.category()
            );
            assert_ne!(hint, error.to_string());
        }
    }

    #[test]
    fn exit_codes_follow_the_category() {
        let code = |error: SeleniumBaseError| error.exit_code();
        assert_eq!(code(SeleniumBaseError::assertion_failed("x")), 1);
        assert_eq!(code(SeleniumBaseError::invalid_config("x")), 2);
        assert_eq!(code(SeleniumBaseError::element_not_found("#x")), 3);
        assert_eq!(code(SeleniumBaseError::wait_timeout("x", None)), 3);
        assert_eq!(code(SeleniumBaseError::session_not_started()), 4);
        assert_eq!(code(SeleniumBaseError::navigation("u", "r")), 5);
        assert_eq!(code(SeleniumBaseError::database("x".to_owned())), 6);
        assert_eq!(code(SeleniumBaseError::mcp("t", "r")), 7);
        for error in one_of_each() {
            assert!((1..=7).contains(&error.exit_code()), "{error}");
        }
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn a_plugin_error_keeps_the_plugins_name_and_its_message() {
        use seleniumbase_rs_plugin::PluginError;

        let error = SeleniumBaseError::from(PluginError::Hook {
            plugin: "adblock".to_owned(),
            hook: "on_page_created",
            message: "boom".to_owned(),
        });
        assert!(
            matches!(error.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "adblock"),
            "{error:?}"
        );
        assert!(error.to_string().contains("on_page_created"), "{error}");
        assert!(error.hint().unwrap().contains("`adblock`"));
        assert_eq!(error.exit_code(), 4);

        let missing = SeleniumBaseError::from(PluginError::MissingDependency {
            plugin: "stealth".to_owned(),
            missing: "user-agent".to_owned(),
        });
        assert!(matches!(missing.kind(), ErrorKind::Plugin{ plugin, .. } if plugin == "stealth"));
        assert!(missing.to_string().contains("`user-agent`"), "{missing}");

        let other = SeleniumBaseError::from(PluginError::other("no reason"));
        assert!(matches!(other.kind(), ErrorKind::Plugin{ plugin, .. } if plugin.is_empty()));
        assert!(other.hint().unwrap().starts_with("A plugin"));
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn the_newer_plugin_errors_name_the_plugin_that_is_at_fault() {
        use seleniumbase_rs_plugin::PluginError as E;

        let named = |error: E| match SeleniumBaseError::from(error).into_kind() {
            ErrorKind::Plugin { plugin, .. } => plugin,
            other => panic!("{other:?}"),
        };
        let owned = |text: &str| text.to_owned();

        assert_eq!(
            named(E::Unsupported {
                plugin: owned("tor"),
                capability: owned("net.intercept"),
                host: "an embedded webview",
            }),
            "tor"
        );
        assert_eq!(
            named(E::Capability {
                plugin: owned("shield"),
                capability: owned("launch.args"),
                reason: owned("it is required but not granted"),
            }),
            "shield"
        );
        assert_eq!(named(E::Undeclared(owned("legacy"))), "legacy");
        assert_eq!(
            named(E::Conflict {
                a: owned("tor"),
                b: owned("vpn"),
            }),
            "tor",
            "the plugin that declares the conflict"
        );
        assert_eq!(
            named(E::Sealed {
                field: "proxy",
                a: owned("tor"),
                b: owned("vpn"),
            }),
            "vpn",
            "the plugin that tried to change what the other sealed"
        );
        assert_eq!(named(E::Cycle(vec![owned("a"), owned("b")])), "");
        assert_eq!(named(E::Config(owned("bad option"))), "");

        let denied = SeleniumBaseError::from(E::Capability {
            plugin: owned("shield"),
            capability: owned("launch.args"),
            reason: owned("it is required but not granted"),
        });
        assert!(denied.to_string().contains("not granted"), "{denied}");
        let hint = denied.hint().unwrap();
        assert!(
            hint.contains("`shield`") && hint.contains("with_trusted"),
            "{hint}"
        );
    }

    #[test]
    fn the_strategy_named_in_an_error_is_the_one_the_lookup_uses() {
        let strategy =
            |selector: &str| match SeleniumBaseError::element_not_found(selector).into_kind() {
                ErrorKind::ElementNotFound { strategy, .. } => strategy,
                other => panic!("{other}"),
            };
        assert_eq!(strategy("text=Home"), "link text");
        assert_eq!(strategy("p_link=Ho"), "partial link text");
        assert_eq!(strategy("parent::div"), "xpath");
        assert_eq!(strategy("(//a)[2]"), "xpath");
        assert_eq!(
            strategy("name=q"),
            "css selector",
            "name= is not a strategy, so it is looked up as CSS"
        );
    }

    #[test]
    fn a_likely_mistake_in_a_selector_is_pointed_out() {
        let advice = |selector: &str| selector_advice(selector).unwrap_or_default();
        assert!(
            advice("lnk=Home").contains("`link=Home`"),
            "{}",
            advice("lnk=Home")
        );
        assert!(advice("css=#a").contains("Drop the `css=` prefix"));
        assert!(advice("xpath=//a").contains("Drop the `xpath=` prefix"));
        assert!(advice("id=main").contains("`#main`"));
        assert!(advice("name=q").contains("[name=\"q\"]"));
        assert!(advice("div[@id='x']").contains("`//div[@id='x']`"));
        assert!(advice("#a[").contains("not balanced"));
        assert!(advice("  ").contains("empty"));
        for fine in [
            "#ok",
            "a[href='x']",
            "//a[@id='(']",
            "link=Foo (bar",
            "input[name=q]",
        ] {
            assert_eq!(selector_advice(fine), None, "{fine}");
        }
    }

    #[test]
    fn the_not_found_hint_carries_the_selector_advice() {
        let hint = SeleniumBaseError::element_not_found("lnk=Home")
            .hint()
            .unwrap();
        assert!(
            hint.contains("lnk=Home") && hint.contains("`link=Home`"),
            "{hint}"
        );
    }

    #[test]
    fn close_matches_allow_a_typo_or_two_but_not_a_different_word() {
        let tools = ["click_element", "type_text", "open_url", "close_browser"];
        assert_eq!(closest_match("clik_element", tools), Some("click_element"));
        assert_eq!(closest_match("Open_URL", tools), Some("open_url"));
        assert_eq!(closest_match("lnik", ["link", "name"]), Some("link"));
        assert_eq!(closest_match("open", ["close"]), None);
        assert_eq!(closest_match("make_coffee", tools), None);
        assert_eq!(closest_match("type_text", tools), None, "not a typo");
    }

    #[test]
    fn hints_follow_what_the_backend_said() {
        let hint = |error: SeleniumBaseError| error.hint().unwrap();
        assert!(
            hint(SeleniumBaseError::cdp_driver(
                "Execution context was destroyed"
            ))
            .contains("navigated away")
        );
        assert!(
            hint(SeleniumBaseError::cdp_driver(
                "ReferenceError: x is not defined"
            ))
            .contains("script threw")
        );
        assert!(
            hint(SeleniumBaseError::network("https://a.test", 403, "no")).contains("credentials")
        );
        assert!(
            hint(SeleniumBaseError::network("https://a.test", 503, "no")).contains("Server error")
        );
        assert!(
            hint(SeleniumBaseError::from(std::io::Error::from(
                std::io::ErrorKind::NotFound
            )))
            .contains("does not exist")
        );
    }

    #[test]
    fn display_is_actionable() {
        let err = SeleniumBaseError::patcher("chromedriver", "checksum mismatch");
        let msg = err.to_string();
        assert!(msg.contains("chromedriver"));
        assert!(msg.contains("checksum mismatch"));
    }

    /// What the `error-backtrace` feature adds after the hint of `{:?}`: the backtrace, when
    /// `RUST_BACKTRACE` made one be captured.
    #[cfg(feature = "error-backtrace")]
    fn backtrace_suffix(error: &SeleniumBaseError, color: bool) -> String {
        error.backtrace().map_or_else(String::new, |backtrace| {
            format!(
                "\n{}",
                crate::common::color::format_backtrace(&backtrace.to_string(), color)
            )
        })
    }

    /// Without the `error-backtrace` feature `{:?}` ends with the hint.
    #[cfg(not(feature = "error-backtrace"))]
    fn backtrace_suffix(_error: &SeleniumBaseError, _color: bool) -> String {
        String::new()
    }

    #[test]
    fn debug_is_the_message_and_the_hint_so_a_failing_main_reads_well() {
        for error in one_of_each() {
            let shown = format!("{error:?}");
            let hint = error.hint().expect("every error has a hint");
            assert_eq!(
                shown,
                format!("{error}\nhint: {hint}{}", backtrace_suffix(&error, false)),
                "{}",
                error.category()
            );
            assert!(!shown.contains(" { "), "{shown}");
        }
        // What `fn main() -> Result<(), SeleniumBaseError>` prints on failure.
        let printed = format!(
            "Error: {:?}",
            SeleniumBaseError::element_not_found("button")
        );
        assert!(
            printed
                .starts_with("Error: element not found: button (strategy: css selector)\nhint: "),
            "{printed}"
        );
        assert!(!printed.contains("ElementNotFound"), "{printed}");
    }

    #[test]
    fn debug_is_styled_only_when_colour_is_on() {
        let error = SeleniumBaseError::element_not_found("button");
        let hint = error.hint().expect("a hint");
        assert_eq!(
            error.debug_with_color(true),
            format!(
                "\x1b[31;1m{error}\x1b[0m\n\x1b[33;1mhint:\x1b[0m \x1b[2m{hint}\x1b[0m{}",
                backtrace_suffix(&error, true)
            )
        );
        assert_eq!(
            error.debug_with_color(false),
            format!("{error}\nhint: {hint}{}", backtrace_suffix(&error, false))
        );
    }

    #[test]

    fn alternate_debug_keeps_a_structured_form() {
        let shown = format!("{:#?}", SeleniumBaseError::wait_timeout("visible #x", None));
        assert!(shown.starts_with("SeleniumBaseError {"), "{shown}");
        assert!(shown.contains("category: \"wait_timeout\""), "{shown}");
        assert!(shown.contains("exit_code: 3"), "{shown}");
        assert!(shown.contains("transient: true"), "{shown}");
        assert!(shown.contains("visible #x"), "{shown}");
        assert!(shown.contains("hint: Some("), "{shown}");
    }

    #[test]
    fn result_ext_attaches_context() {
        let res: std::result::Result<(), std::io::Error> =
            Err(std::io::Error::new(std::io::ErrorKind::NotFound, "oops"));
        let error = res.sb_context("reading config").unwrap_err();
        let msg = error.to_string();
        assert!(msg.contains("reading config"), "{msg}");
        assert!(msg.contains("oops"), "{msg}");
        let source = std::error::Error::source(&error).expect("the io error");
        assert_eq!(source.to_string(), "oops");
        assert_eq!(error.category(), "context");
        assert_eq!(error.exit_code(), 2);

        let inner: Result<()> = Err(SeleniumBaseError::wait_timeout("visible #x", None));
        let wrapped = inner.sb_context("opening the page").unwrap_err();
        assert_eq!(wrapped.category(), "wait_timeout");
        assert_eq!(wrapped.exit_code(), 3);
        assert!(wrapped.is_transient());
    }

    #[test]
    fn a_plugin_value_without_a_cause_has_no_source() {
        let error = SeleniumBaseError::plugin("adblock", "refused");
        assert_eq!(error.to_string(), "plugin error: refused");
        assert!(std::error::Error::source(&error).is_none());
    }

    #[test]
    fn a_database_driver_error_keeps_its_cause() {
        let cause = std::io::Error::other("locked");
        let error = SeleniumBaseError::new(ErrorKind::Database(cause.to_string()), cause);
        assert_eq!(error.to_string(), "database error: locked");
        assert_eq!(error.category(), "database");
        assert_eq!(error.exit_code(), 6);
        let source = std::error::Error::source(&error).expect("the driver error");
        assert_eq!(source.to_string(), "locked");
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn converting_a_plugin_error_keeps_it() {
        use seleniumbase_rs_plugin::PluginError;
        let error = SeleniumBaseError::from(PluginError::DuplicateName("twice".to_owned()));
        assert!(error.to_string().starts_with("plugin error:"));
        match error.kind() {
            ErrorKind::Plugin { plugin, .. } => {
                assert_eq!(plugin, "twice");
            }
            other => panic!("{other}"),
        }
        assert!(
            std::error::Error::source(&error)
                .expect("the plugin error")
                .downcast_ref::<PluginError>()
                .is_some()
        );
    }

    #[test]
    fn remediation_classifies_error_kinds_and_unwraps_context() {
        assert_eq!(
            SeleniumBaseError::wait_timeout("visible #x", None).remediation(),
            ErrorRemediation::Retry,
        );
        assert!(
            SeleniumBaseError::stale_element("#x")
                .remediation()
                .is_retryable()
        );
        assert_eq!(
            SeleniumBaseError::network("https://example.test", 503, "unavailable").remediation(),
            ErrorRemediation::Retry,
        );
        assert_eq!(
            SeleniumBaseError::browser_disconnected("closed").remediation(),
            ErrorRemediation::RestartSession,
        );
        assert_eq!(
            SeleniumBaseError::session_not_started().remediation(),
            ErrorRemediation::RestartSession,
        );
        assert_eq!(
            SeleniumBaseError::captcha("Turnstile", 3, "did not clear").remediation(),
            ErrorRemediation::SolveChallenge,
        );
        assert_eq!(
            SeleniumBaseError::invalid_selector("[").remediation(),
            ErrorRemediation::FixInput,
        );
        assert_eq!(
            SeleniumBaseError::strict_mode_violation(".row", 3).remediation(),
            ErrorRemediation::FixInput,
        );
        assert_eq!(
            SeleniumBaseError::assertion_failed("mismatch").remediation(),
            ErrorRemediation::Terminal,
        );
        assert_eq!(
            SeleniumBaseError::element_not_found("#missing").remediation(),
            ErrorRemediation::Terminal,
        );
        assert_eq!(
            SeleniumBaseError::from(ErrorKind::WebDriver(DriverError::new(
                DriverErrorKind::TimedOut,
                "timed out",
            )))
            .remediation(),
            ErrorRemediation::Retry,
        );

        let wrapped: Result<()> = Err(SeleniumBaseError::captcha("Turnstile", 1, "blocked"));
        assert_eq!(
            wrapped
                .sb_context("checkout step")
                .unwrap_err()
                .remediation(),
            ErrorRemediation::SolveChallenge,
        );
        assert_eq!(
            ErrorRemediation::SolveChallenge.to_string(),
            "solve_challenge"
        );
        assert!(!ErrorRemediation::FixInput.is_retryable());
    }

    #[test]
    fn format_pretty_renders_plain_and_colored_diagnostics_with_causes() {
        let root = std::io::Error::other("disk full");
        let err = SeleniumBaseError::new(ErrorKind::Database("could not save".to_owned()), root);

        let plain = err.format_pretty(false);
        assert!(
            !plain.contains('\x1b'),
            "plain must have no escapes: {plain:?}"
        );
        assert!(
            plain.starts_with("[FAIL] sbrs::database [TERMINAL]\n"),
            "{plain}"
        );
        assert!(
            plain.contains("  x database error: could not save\n"),
            "{plain}"
        );
        assert!(plain.contains("  -> caused by: disk full\n"), "{plain}");
        assert!(plain.contains("  hint: "), "{plain}");

        let colored = err.format_pretty(true);
        assert!(
            colored.contains("\x1b[31;1m[FAIL]\x1b[0m"),
            "bold red [FAIL]: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[36;1msbrs::database\x1b[0m"),
            "bold cyan category: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[31;1m[TERMINAL]\x1b[0m"),
            "bold red remediation badge: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[31;1mx database error: could not save\x1b[0m"),
            "bold red message: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[2m-> caused by:\x1b[0m \x1b[33mdisk full\x1b[0m"),
            "dim label + yellow cause: {colored:?}"
        );
        assert!(
            colored.contains("\x1b[33;1mhint:\x1b[0m \x1b[36m"),
            "yellow hint label + cyan hint text: {colored:?}"
        );

        // Deduplicates a direct I/O source whose text already ends the message.
        let io_err = SeleniumBaseError::from(std::io::Error::other("permission denied"));
        let io_plain = io_err.format_pretty(false);
        assert!(
            !io_plain.contains("-> caused by:"),
            "duplicate suffix cause should be omitted: {io_plain}"
        );
    }

    #[test]
    fn format_pretty_covers_all_remediation_badges_and_sanitizes_escapes() {
        let retry = SeleniumBaseError::wait_timeout("visible #save", None).format_pretty(false);
        assert!(retry.contains("[RETRY]"), "{retry}");

        let restart = SeleniumBaseError::session_not_started().format_pretty(false);
        assert!(restart.contains("[RESTART SESSION]"), "{restart}");

        let challenge =
            SeleniumBaseError::captcha("Turnstile", 2, "not cleared").format_pretty(false);
        assert!(challenge.contains("[SOLVE CHALLENGE]"), "{challenge}");

        let fix = SeleniumBaseError::invalid_selector("[").format_pretty(false);
        assert!(fix.contains("[FIX INPUT]"), "{fix}");

        // Hostile terminal escapes in message, cause, and hint must be neutralized.
        let hostile_cause = std::io::Error::other("bad\x1b]0;owned\x07");
        let hostile = SeleniumBaseError::new(
            ErrorKind::ElementNotFound {
                selector: "#x\x1b[2J".to_owned(),
                strategy: "css".to_owned(),
            },
            hostile_cause,
        );
        let plain = hostile.format_pretty(false);
        assert!(
            !plain.contains('\x1b') && !plain.contains('\x07'),
            "{plain:?}"
        );
        assert!(plain.contains('\u{fffd}'), "{plain:?}");

        let colored = hostile.format_pretty(true);
        assert!(
            !colored.contains("\x1b[2J")
                && !colored.contains("\x1b]0;")
                && !colored.contains('\x07'),
            "{colored:?}"
        );
        assert!(colored.contains('\u{fffd}'), "{colored:?}");

        let auto = SeleniumBaseError::session_not_started().pretty();
        assert!(auto.contains("sbrs::session_not_started"), "{auto}");
    }

    #[cfg(feature = "error-backtrace")]
    #[test]
    fn error_backtrace_feature_exposes_backtrace_and_formats_in_color() {
        let err = SeleniumBaseError::session_not_started();
        // `backtrace()` compiles and returns Option without panicking whether RUST_BACKTRACE is set or not.
        let _ = err.backtrace();

        let captured = std::backtrace::Backtrace::force_capture();
        let formatted = crate::common::color::format_backtrace(&captured.to_string(), true);
        assert!(
            formatted.contains("\x1b[36m0:\x1b[0m"),
            "frame 0 is labelled: {formatted}"
        );
        assert!(formatted.contains('\x1b'));
    }
}
