use super::driver::DriverErrorKind;
use super::kind::ErrorKind;
use super::selector::{AutoKind, classify_auto, is_xpath_selector};

/// The advice of [`SeleniumBaseError::hint`](crate::error::SeleniumBaseError::hint).
pub(super) fn hint_for(kind: &ErrorKind) -> String {
    if let Some(text) = element_hint(kind) {
        return text;
    }
    if let Some(text) = browser_and_engine_hint(kind) {
        return text;
    }
    if let Some(text) = io_and_data_hint(kind) {
        return text;
    }
    lifecycle_and_domain_hint(kind)
}

fn element_hint(kind: &ErrorKind) -> Option<String> {
    match kind {
        ErrorKind::ElementNotFound { selector, strategy } => {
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
            Some(hint)
        }
        ErrorKind::ElementNotInteractable { selector, reason } => Some(format!(
            "`{selector}` was found but could not be used ({reason}). It is usually hidden, \
             disabled, covered by another element such as a banner or a dialog, or outside \
             the window: wait for it to be visible and enabled, scroll it into view, or \
             close what covers it."
        )),
        ErrorKind::StaleElement { selector } => Some(format!(
            "The page changed between finding `{selector}` and using it, so the old \
             reference points at nothing. Find the element again right before acting on it."
        )),
        ErrorKind::StrictModeViolation { selector, count } => Some(format!(
            "`{selector}` matched {count} elements, and a strict locator acts only on one. \
             Make the selector more specific, search inside a container with a nested \
             locator, or pick one with .first(), .last() or .nth(i)."
        )),
        ErrorKind::InvalidSelector(detail) => {
            let mut hint = "The selector is not valid syntax. Check its brackets and quotes, \
                            start XPath with // or (, and write CSS such as #id, .class or \
                            [name=\"q\"]."
                .to_owned();
            if let Some(advice) = selector_advice(detail) {
                hint.push(' ');
                hint.push_str(&advice);
            }
            Some(hint)
        }
        _ => None,
    }
}

fn browser_and_engine_hint(kind: &ErrorKind) -> Option<String> {
    match kind {
        ErrorKind::BrowserLaunch { binary, .. } => Some(format!(
            "The browser at '{binary}' could not be started. It may be missing or not \
             executable, or another browser may be using the same profile: run `sbrs \
             doctor`, install one with `sbrs install`, or set an explicit binary path in \
             BrowserConfig."
        )),
        ErrorKind::BrowserDisconnected { .. } => Some(
            "The browser crashed, was closed, or stopped answering. Start a new session; \
             if it keeps happening, run it headed to watch it, and check free memory."
                .to_owned(),
        ),
        ErrorKind::SessionNotStarted => Some(
            "There is no browser to act on. Start one first (BaseCase::new, or \
             start_browser in the MCP server), and do not use a session after quit()."
                .to_owned(),
        ),
        ErrorKind::Navigation { url, .. } => Some(format!(
            "Check that '{url}' is spelled right and reachable from this machine, and that \
             DNS, TLS certificates and any proxy settings are correct; open it in an \
             ordinary browser to compare."
        )),
        ErrorKind::WebDriver(error) => Some(driver_hint(error.kind()).to_owned()),
        ErrorKind::CdpDriver(message) => Some(cdp_hint(message).to_owned()),
        ErrorKind::Playwright(_) => Some(
            "The Playwright session failed. Check that its browser is installed and still \
             running, and that the page was not closed, then retry."
                .to_owned(),
        ),
        ErrorKind::Patcher { path, .. } => Some(format!(
            "Ensure '{path}' is a valid chromedriver binary and that you have write \
             permissions."
        )),
        ErrorKind::Stealth { .. } => Some(
            "A stealth setting could not be applied. Check that the fingerprint does not \
             contradict itself (Fingerprint::validate, or validate_fingerprint in the MCP \
             server) and that the browser is Chromium-based."
                .to_owned(),
        ),
        ErrorKind::Gui(_) => Some(
            "Desktop input could not be sent. The program may lack the accessibility \
             (input) permission, or there may be no display: grant the permission, or \
             run where a display is available."
                .to_owned(),
        ),
        _ => None,
    }
}

fn io_and_data_hint(kind: &ErrorKind) -> Option<String> {
    match kind {
        ErrorKind::Network { status, url, .. } => Some(network_hint(*status, url)),
        ErrorKind::Download { url, .. } => Some(format!(
            "Verify the URL '{url}' returns a file and that the destination path is writable."
        )),
        ErrorKind::Io(error) => Some(io_hint(error.kind()).to_owned()),
        ErrorKind::Json(error) => Some(format!(
            "Text that should be JSON is not valid JSON, or has the wrong shape (line {}, \
             column {}). Check the file, argument or response it came from.",
            error.line(),
            error.column()
        )),
        ErrorKind::Parse { .. } => Some(
            "Check where the value came from (an argument, a configuration file or an \
             environment variable) and give it in the expected form."
                .to_owned(),
        ),
        ErrorKind::InvalidConfig(_) => Some(
            "Review the configuration values passed to the builder, the command line or \
             the environment; `sbrs doctor` checks the browser setup."
                .to_owned(),
        ),
        ErrorKind::Screenshot(_) => Some(
            "The browser could not capture the page. The window may be minimised or the \
             tab closed: bring the window forward and retry, or capture one element instead \
             of the whole page."
                .to_owned(),
        ),
        ErrorKind::Pdf(_) => Some(
            "The PDF could not be made or read. Printing a page needs a Chromium-based \
             browser; reading one needs a valid file, and its password if it is encrypted."
                .to_owned(),
        ),
        ErrorKind::Database(_) => Some(
            "The results or profile database could not be read or written. Check its path \
             (--db or SB_REPORT_DB), that no other program holds it open, and the free disk \
             space."
                .to_owned(),
        ),
        _ => None,
    }
}

fn lifecycle_and_domain_hint(kind: &ErrorKind) -> String {
    match kind {
        ErrorKind::WaitTimeout(operation) => format!(
            "The condition was still not met when the time ran out ({operation}). The page \
             may be slower than expected, or the condition may never hold: raise the \
             timeout, or check the condition by hand on the page."
        ),
        ErrorKind::AssertionFailed(_) => "The page did not match what the test expected. Compare \
             the expected value with what the page shows now (a screenshot or the page \
             source helps); if the page is still changing, wait for it before asserting."
            .to_owned(),
        ErrorKind::Unsupported(_) => "This is not available with the current browser, engine or \
             build features. DevTools features need a Chromium-based browser; other methods \
             name the crate feature they need in their documentation."
            .to_owned(),
        ErrorKind::Captcha {
            captcha, attempts, ..
        } => format!(
            "The {captcha} widget was found and pressed {attempts} time(s), but the page \
             never showed it cleared. A harder challenge may have followed, the site may \
             refuse this browser, or the press may have missed the box: watch a headed run, \
             give SolveOptions more attempts or rounds or a longer verify_timeout, or finish the \
             widget by hand."
        ),
        ErrorKind::Authentication(_) => {
            "Check credentials, TOTP seed, and clock skew for MFA.".to_owned()
        }
        ErrorKind::Mcp { tool, .. } => {
            format!("Inspect the MCP tool '{tool}' arguments and server logs.")
        }
        ErrorKind::PythonMigration(_) => "Part of the Python test has no Rust equivalent yet. \
             Review the generated TODO comments and port those lines by hand; \
             parity/api.toml lists what is supported."
            .to_owned(),
        ErrorKind::TestLifecycle(_) => "The test, its browser start or its cleanup failed; read \
             each message, starting with the test's own error, since a later failure is \
             often a consequence of the first."
            .to_owned(),
        ErrorKind::Plugin { plugin, .. } => plugin_hint(plugin),
        ErrorKind::Context { .. } => {
            "Read the message for the step that failed, then the error after the colon.".to_owned()
        }
        _ => "Inspect the error message and retry if transient.".to_owned(),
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
    if let Some(advice) = prefix_advice(trimmed) {
        return Some(advice);
    }
    structure_advice(trimmed)
}

fn prefix_advice(trimmed: &str) -> Option<String> {
    let (prefix, rest) = trimmed.split_once('=')?;
    let is_word = !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_lowercase() || c == '_');
    let known = KNOWN_PREFIXES
        .iter()
        .any(|known| known.trim_end_matches('=') == prefix);
    if !is_word || known {
        return None;
    }
    match prefix {
        "css" => Some(format!(
            "Drop the `css=` prefix: a plain selector is read as CSS (`{rest}`)."
        )),
        "xpath" => Some(format!(
            "Drop the `xpath=` prefix: a selector starting with // is read as XPath (`{rest}`)."
        )),
        "id" => Some(format!(
            "`id=` is not a selector strategy here; write `#{rest}` instead."
        )),
        "name" => Some(format!(
            "`name=` is not a selector strategy here; write `[name=\"{rest}\"]` instead."
        )),
        _ => {
            let names = KNOWN_PREFIXES.map(|known| known.trim_end_matches('='));
            closest_match(prefix, names).map(|closest| format!("Did you mean `{closest}={rest}`?"))
        }
    }
}

fn structure_advice(trimmed: &str) -> Option<String> {
    // Link text is plain text: brackets and quotes in it mean nothing.
    if !matches!(classify_auto(trimmed).0, AutoKind::Css | AutoKind::XPath) {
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
    for ch in text.chars() {
        match (quote, ch) {
            (Some(open_quote), cur) if cur == open_quote => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(ch),
            (None, '[' | '(') => open.push(ch),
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
    const CHARS_PER_ALLOWED_EDIT: usize = 3;
    let wanted = input.to_lowercase();
    let limit = (wanted.chars().count().div_ceil(CHARS_PER_ALLOWED_EDIT)).max(1);
    candidates
        .into_iter()
        .filter(|candidate| *candidate != input)
        .map(|candidate| (edit_distance(&wanted, &candidate.to_lowercase()), candidate))
        .filter(|(distance, _)| *distance <= limit)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

/// The Levenshtein distance between `left` and `right`, in characters.
fn edit_distance(left: &str, right: &str) -> usize {
    let right_chars: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right_chars.len()).collect();
    for (i, left_ch) in left.chars().enumerate() {
        let mut current = Vec::with_capacity(right_chars.len() + 1);
        current.push(i + 1);
        for (j, right_ch) in right_chars.iter().enumerate() {
            let substitute = previous[j] + usize::from(left_ch != *right_ch);
            current.push(substitute.min(previous[j + 1] + 1).min(current[j] + 1));
        }
        previous = current;
    }
    previous[right_chars.len()]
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
    const HTTP_UNAUTHORIZED: u16 = 401;
    const HTTP_FORBIDDEN: u16 = 403;
    const HTTP_NOT_FOUND: u16 = 404;
    const HTTP_GONE: u16 = 410;
    const HTTP_TOO_MANY_REQUESTS: u16 = 429;
    const HTTP_SERVER_ERROR_START: u16 = 500;

    match status {
        HTTP_SERVER_ERROR_START.. => format!(
            "Server error at {url}. Retry after a short delay or inspect the service status."
        ),
        HTTP_UNAUTHORIZED | HTTP_FORBIDDEN => format!(
            "{url} refused the request ({status}): it needs credentials or a permission the \
             request did not carry. Log in first, or check the headers, cookies and API key."
        ),
        HTTP_NOT_FOUND | HTTP_GONE => {
            format!("{url} does not exist ({status}). Check the address for a typo.")
        }
        HTTP_TOO_MANY_REQUESTS => format!(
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
