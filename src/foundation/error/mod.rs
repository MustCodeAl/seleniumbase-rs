//! Structured errors, recovery remediation, diagnostic hints, and terminal formatting.

pub mod color;
mod driver;
mod format;
mod hint;
mod kind;
mod remediation;
pub(crate) mod selector;
#[cfg(test)]
mod tests;
#[cfg(feature = "webdriver")]
mod webdriver;

use std::time::Duration;

pub use driver::{DriverError, DriverErrorKind};
pub(crate) use format::remediation_badge;
#[cfg(any(feature = "mcp-server", test))]
pub(crate) use hint::{closest_match, selector_advice};
pub use kind::ErrorKind;
pub use remediation::ErrorRemediation;
use selector::guess_strategy;

/// Shorthand result type used throughout the crate.
pub type Result<T> = std::result::Result<T, SeleniumBaseError>;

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

        format::write_plain_or_styled(
            self,
            hint.as_deref(),
            #[cfg(feature = "error-backtrace")]
            self.backtrace(),
            f,
            color::stderr_color(),
        )
    }
}

/// A WebDriver library error is what the escape hatches (`Element::as_webdriver_element`,
/// `BrowserSession::webdriver`) return, so `?` on their results gives this crate's error.
///
/// The driver's `invalid session id` is [`BrowserDisconnected`](ErrorKind::BrowserDisconnected)
/// and its `invalid selector` is [`InvalidSelector`](ErrorKind::InvalidSelector); every
/// other answer is [`WebDriver`](ErrorKind::WebDriver) with its [`DriverErrorKind`].
#[cfg(feature = "webdriver")]
impl From<thirtyfour::error::WebDriverError> for SeleniumBaseError {
    fn from(error: thirtyfour::error::WebDriverError) -> Self {
        webdriver::error_kind_from_webdriver(error).into()
    }
}

#[cfg(feature = "webdriver")]
impl From<thirtyfour::bidi::BidiError> for SeleniumBaseError {
    fn from(error: thirtyfour::bidi::BidiError) -> Self {
        Self::from(thirtyfour::error::WebDriverError::from(error))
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

    /// Attaches the underlying error that caused this failure as
    /// [`Error::source`](std::error::Error::source).
    #[must_use]
    pub fn with_source<E>(mut self, source: E) -> Self
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        self.source = Some(Box::new(source));
        self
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
    /// let hint = SeleniumBaseError::element_not_found("lnk=Home")
    ///     .hint()
    ///     .ok_or("expected remediation hint")?;
    /// assert!(hint.contains("link="), "{hint}");
    /// # Ok::<(), &'static str>(())
    /// ```
    #[must_use]
    pub fn hint(&self) -> Option<String> {
        Some(hint::hint_for(&self.innermost().kind))
    }

    /// Returns the configuration message if this error is [`ErrorKind::InvalidConfig`].
    #[must_use]
    pub fn invalid_config_message(&self) -> Option<&str> {
        match &*self.kind {
            ErrorKind::InvalidConfig(message) => Some(message.as_str()),
            _ => None,
        }
    }

    /// Returns `true` if this error is an authentication failure ([`ErrorKind::Authentication`]).
    #[must_use]
    pub fn is_authentication(&self) -> bool {
        matches!(&*self.kind, ErrorKind::Authentication(_))
    }

    /// Returns `true` if this error is a Playwright driver failure ([`ErrorKind::Playwright`]).
    #[must_use]
    pub fn is_playwright(&self) -> bool {
        matches!(&*self.kind, ErrorKind::Playwright(_))
    }

    /// Returns `true` if this error describes the page or browser session failing during an action.
    #[must_use]
    pub fn concerns_page(&self) -> bool {
        matches!(
            &*self.kind,
            ErrorKind::ElementNotFound { .. }
                | ErrorKind::ElementNotInteractable { .. }
                | ErrorKind::StaleElement { .. }
                | ErrorKind::StrictModeViolation { .. }
                | ErrorKind::InvalidSelector(_)
                | ErrorKind::WaitTimeout(_)
                | ErrorKind::AssertionFailed(_)
                | ErrorKind::Navigation { .. }
                | ErrorKind::CdpDriver(_)
                | ErrorKind::WebDriver(_)
        )
    }

    /// Returns the element selector named by this error, if any.
    #[must_use]
    pub fn selector(&self) -> Option<&str> {
        match &*self.kind {
            ErrorKind::ElementNotFound { selector, .. }
            | ErrorKind::ElementNotInteractable { selector, .. }
            | ErrorKind::StrictModeViolation { selector, .. }
            | ErrorKind::StaleElement { selector } => Some(selector.as_str()),
            _ => None,
        }
    }

    /// Returns the URL named by this error, if any.
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        match &*self.kind {
            ErrorKind::Navigation { url, .. }
            | ErrorKind::Network { url, .. }
            | ErrorKind::Download { url, .. } => Some(url.as_str()),
            _ => None,
        }
    }

    /// Returns the malformed-selector text if this error is [`ErrorKind::InvalidSelector`].
    #[must_use]
    pub(crate) fn invalid_selector_reason(&self) -> Option<&str> {
        match &*self.kind {
            ErrorKind::InvalidSelector(selector) => Some(selector.as_str()),
            _ => None,
        }
    }

    /// Returns `true` if this error is [`ErrorKind::WaitTimeout`].
    #[must_use]
    pub(crate) fn is_wait_timeout(&self) -> bool {
        matches!(&*self.kind, ErrorKind::WaitTimeout(_))
    }

    /// Returns `true` if this error is [`ErrorKind::ElementNotFound`].
    #[must_use]
    pub(crate) fn is_element_not_found(&self) -> bool {
        matches!(&*self.kind, ErrorKind::ElementNotFound { .. })
    }

    /// Returns `true` if this error is [`ErrorKind::ElementNotInteractable`].
    #[must_use]
    pub(crate) fn is_element_not_interactable(&self) -> bool {
        matches!(&*self.kind, ErrorKind::ElementNotInteractable { .. })
    }

    /// Returns the raw CDP driver message if this error is [`ErrorKind::CdpDriver`].
    #[must_use]
    pub(crate) fn cdp_driver_message(&self) -> Option<&str> {
        match &*self.kind {
            ErrorKind::CdpDriver(message) => Some(message.as_str()),
            _ => None,
        }
    }

    /// Returns `true` if this error is [`ErrorKind::Download`].
    #[cfg(feature = "webdriver")]
    #[must_use]
    pub(crate) fn is_download(&self) -> bool {
        matches!(&*self.kind, ErrorKind::Download { .. })
    }

    /// Returns `true` if retrying this error cannot succeed while polling.
    #[cfg(feature = "webdriver")]
    #[must_use]
    pub(crate) fn is_permanent_wait(&self) -> bool {
        matches!(
            &*self.kind,
            ErrorKind::InvalidSelector(_)
                | ErrorKind::InvalidConfig(_)
                | ErrorKind::Unsupported(_)
                | ErrorKind::SessionNotStarted
                | ErrorKind::BrowserDisconnected { .. }
        )
    }

    /// Translates WebDriver stale-reference and not-interactable responses into
    /// selector-named domain errors ([`ErrorKind::StaleElement`] / [`ErrorKind::ElementNotInteractable`]).
    #[cfg(feature = "webdriver")]
    #[must_use]
    pub(crate) fn with_element_selector(self, selector: &str) -> Self {
        match &*self.kind {
            ErrorKind::WebDriver(driver) => match driver.kind() {
                DriverErrorKind::StaleElement => Self::stale_element(selector),
                DriverErrorKind::ElementNotInteractable => {
                    Self::element_not_interactable(selector, driver.summary())
                }
                _ => self,
            },
            _ => self,
        }
    }

    /// Returns the failure detail if this error is [`ErrorKind::AssertionFailed`].
    #[cfg(any(feature = "webdriver", test))]
    #[must_use]
    pub(crate) fn assertion_failed_message(&self) -> Option<&str> {
        match &*self.kind {
            ErrorKind::AssertionFailed(message) => Some(message.as_str()),
            _ => None,
        }
    }

    /// Rewrites [`ErrorKind::Plugin`] failures into [`ErrorKind::InvalidConfig`] for CLI usage reporting.
    #[cfg(all(feature = "cli", feature = "plugins"))]
    #[must_use]
    pub(crate) fn into_plugin_usage_error(self) -> Self {
        match &*self.kind {
            ErrorKind::Plugin { plugin, reason } if plugin.is_empty() => {
                Self::invalid_config(reason.clone())
            }
            ErrorKind::Plugin { plugin, reason } => {
                Self::invalid_config(format!("plugin `{plugin}`: {reason}"))
            }
            _ => self,
        }
    }

    /// The `{:?}` text with colour forced on or off, for tests.
    #[cfg(test)]
    pub(super) fn debug_with_color(&self, on: bool) -> String {
        let mut text = String::new();
        let hint = self.hint();
        if let Err(err) = format::write_plain_or_styled(
            self,
            hint.as_deref(),
            #[cfg(feature = "error-backtrace")]
            self.backtrace(),
            &mut text,
            on,
        ) {
            panic!("formatting SeleniumBaseError into String failed: {err}");
        }
        text
    }

    /// Formats this error as a multi-line console diagnostic with a status
    /// header, sanitized message, distinct source chain links, and recovery
    /// hint, adapting styling to [`color::TerminalCaps`].
    #[must_use]
    pub fn format_pretty_for(&self, caps: color::TerminalCaps) -> String {
        use std::error::Error as _;

        format::format_pretty(
            self.category(),
            self.remediation(),
            self.kind(),
            &self.to_string(),
            self.source(),
            self.hint().as_deref(),
            #[cfg(feature = "error-backtrace")]
            self.backtrace(),
            caps,
        )
    }

    /// Formats this error as a multi-line console diagnostic with a status
    /// header, sanitized message, distinct source chain links, and recovery
    /// hint.
    ///
    /// Pass `color = true` for ANSI styling or `color = false` for plain text
    /// without escape sequences. All dynamic text passes through
    /// [`color::sanitize`] first so untrusted page or driver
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
    pub fn format_pretty(&self, on: bool) -> String {
        self.format_pretty_for(if on {
            color::TerminalCaps::TRUECOLOR
        } else {
            color::TerminalCaps::PLAIN
        })
    }

    /// Formats this error with [`Self::format_pretty_for`], adapting ANSI styling
    /// and undercurl fallback to standard error capabilities
    /// (`TerminalCaps::detect_stderr()`).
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
        self.format_pretty_for(color::TerminalCaps::detect_stderr())
    }

    /// Returns the failure reason if this error is [`ErrorKind::Navigation`].
    #[cfg(feature = "plugins")]
    #[must_use]
    pub(crate) fn navigation_reason(&self) -> Option<&str> {
        match &*self.kind {
            ErrorKind::Navigation { reason, .. } => Some(reason.as_str()),
            _ => None,
        }
    }
}

#[cfg(feature = "webdriver")]
pub(crate) use webdriver::driver_kind;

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
