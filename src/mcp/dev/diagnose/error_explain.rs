//! `explain_error` implementation: error classification, reconstruction, hints, and docs matching.

use serde_json::{Map, Value, json};

use super::{MAX_ECHO, cut};
use crate::error::{DriverError, DriverErrorKind, ErrorKind, SeleniumBaseError};
use crate::mcp::failure::FailureReport;
use crate::mcp::support::{json_output, nonempty};
use crate::mcp::tool::{Args, Output, ToolError};

/// The common-problems page.
const COMMON_PROBLEMS: &str = include_str!("../../../../docs/guides/help/common-problems.mdx");

/// The most text of an error message one call reads.
const MAX_TEXT_BYTES: usize = 256 * 1024;

/// Every category of [`SeleniumBaseError`] and the start of the message its
/// `Display` writes, so a message can be told from its text. A test builds each
/// category and checks that its message starts as written here.
pub(super) const CATEGORIES: [(&str, &str); 32] = [
    ("element_not_found", "element not found: "),
    ("element_not_interactable", "element not interactable: "),
    ("stale_element", "stale element reference: "),
    ("strict_mode_violation", "strict mode violation: "),
    ("invalid_selector", "invalid selector: "),
    ("wait_timeout", "wait timeout: "),
    ("browser_launch", "failed to launch browser binary "),
    ("browser_disconnected", "browser disconnected: "),
    ("session_not_started", "no active browser session"),
    ("navigation", "navigation to "),
    ("webdriver", "webdriver command failed: "),
    ("cdp_driver", "CDP driver error: "),
    ("playwright", "playwright error: "),
    ("patcher", "binary patch failed for "),
    ("stealth", "stealth error: "),
    ("network", "network request to "),
    ("download", "download failed for "),
    ("io", "I/O error: "),
    ("json", "JSON error: "),
    ("parse", "parse error: expected "),
    ("invalid_config", "invalid configuration: "),
    ("assertion_failed", "assertion failed: "),
    ("unsupported", "unsupported operation: "),
    ("gui", "GUI input error: "),
    ("screenshot", "screenshot error: "),
    ("pdf", "PDF error: "),
    ("authentication", "authentication error: "),
    ("mcp", "MCP tool "),
    ("python_migration", "Python migration error: "),
    ("test_lifecycle", "browser test lifecycle failed: "),
    ("database", "database error: "),
    ("plugin", "plugin error: "),
];

/// What an MCP server itself says when a call cannot be run, as the `kind` of
/// a failure report, with the start of the message and what to do.
pub(super) const TOOL_KINDS: [(&str, &str, &str); 4] = [
    (
        "no_browser",
        "no browser session is running",
        "A browser tool was called before start_browser. Call start_browser on the cdp, driver \
         or sb server first. The dev server has no browser: it is for the library and the \
         command line, next to a browser server.",
    ),
    (
        "invalid_argument",
        "invalid argument '",
        "A tool argument is missing or has the wrong type. The message names the argument; the \
         tool's input schema in tools/list says what it takes.",
    ),
    (
        "refused",
        "refused: ",
        "The server's configuration forbids the request, for example a file name that leaves \
         the output directory. Choose a name inside it, or ask the operator to change the \
         setting.",
    ),
    (
        "unknown_tool",
        "unknown tool: ",
        "No tool has that name on this server. tools/list names them; a browser tool is only on \
         the cdp, driver and sb servers, and the library tools only on the dev server.",
    ),
];

/// Every value `explain_error` takes as a category: the library's, then the
/// server's own.
pub(super) const ALL_CATEGORIES: [&str; 36] = [
    "element_not_found",
    "element_not_interactable",
    "stale_element",
    "strict_mode_violation",
    "invalid_selector",
    "wait_timeout",
    "browser_launch",
    "browser_disconnected",
    "session_not_started",
    "navigation",
    "webdriver",
    "cdp_driver",
    "playwright",
    "patcher",
    "stealth",
    "network",
    "download",
    "io",
    "json",
    "parse",
    "invalid_config",
    "assertion_failed",
    "unsupported",
    "gui",
    "screenshot",
    "pdf",
    "authentication",
    "mcp",
    "python_migration",
    "test_lifecycle",
    "database",
    "plugin",
    "no_browser",
    "invalid_argument",
    "refused",
    "unknown_tool",
];

/// What `sbrs` exit statuses mean, as the table of `SeleniumBaseError::exit_code`.
pub(super) const EXIT_MEANING: [(u8, &str); 7] = [
    (1, "a check or a test failed"),
    (
        2,
        "the input was wrong: configuration, selector syntax, a value that does not parse",
    ),
    (
        3,
        "an element could not be found or used, or a wait timed out",
    ),
    (4, "the browser or its driver failed"),
    (5, "the network or a site failed"),
    (6, "a local file or database failed"),
    (7, "the MCP server failed"),
];

/// The sections of the common-problems page that help with `category`.
pub(super) fn docs_headings(category: &str) -> &'static [&'static str] {
    match category {
        "element_not_found"
        | "wait_timeout"
        | "stale_element"
        | "strict_mode_violation"
        | "element_not_interactable"
        | "invalid_selector"
        | "assertion_failed" => &["An element is not found or a wait times out"],
        "webdriver" => &[
            "chromedriver executable not found",
            "An element is not found or a wait times out",
        ],
        "browser_launch" => &[
            "Chrome is not found",
            "Chrome will not start in a container",
            "chromedriver executable not found",
        ],
        "browser_disconnected" => &["Chrome will not start in a container"],
        "patcher" => &["chromedriver is killed or refused on macOS"],
        "stealth" => &["Detected as a bot despite UC mode", "Headless detected"],
        "unsupported" | "playwright" => &[
            "Item not found: a Cargo feature is off",
            "Playwright / rustwright feature not compiling",
        ],
        "invalid_config" | "parse" | "json" => &["Environment variable not applied"],
        "mcp" | "no_browser" | "unknown_tool" => &["MCP server not listing tools"],
        "test_lifecycle" => &["Passes alone, fails in the suite"],
        _ => &[],
    }
}

/// `'name'` at the start of `text` and what follows it.
fn quoted(text: &str) -> (&str, &str) {
    let inner = text.strip_prefix('\'').unwrap_or(text);
    inner.split_once('\'').unwrap_or((inner, ""))
}

const DRIVER_KIND_NEEDLES: &[(&str, DriverErrorKind)] = &[
    ("no such element", DriverErrorKind::ElementNotFound),
    ("stale element", DriverErrorKind::StaleElement),
    ("click intercepted", DriverErrorKind::ElementNotInteractable),
    ("not interactable", DriverErrorKind::ElementNotInteractable),
    ("no such frame", DriverErrorKind::FrameNotFound),
    ("no such window", DriverErrorKind::WindowNotFound),
    ("no such alert", DriverErrorKind::AlertNotFound),
    ("no such cookie", DriverErrorKind::CookieNotFound),
    ("javascript error", DriverErrorKind::ScriptFailed),
    ("session not created", DriverErrorKind::BrowserLaunch),
    ("only supports", DriverErrorKind::BrowserLaunch),
    ("invalid argument", DriverErrorKind::InvalidArgument),
    ("invalid session", DriverErrorKind::Unreachable),
    ("disconnected", DriverErrorKind::Unreachable),
    ("timeout", DriverErrorKind::TimedOut),
    ("timed out", DriverErrorKind::TimedOut),
];

/// The kind of driver failure that `text` describes, from the words the driver used.
///
/// This is the one place that reads the words: the error the text came from is gone, and the
/// text is all there is to tell its advice from.
fn driver_kind_of(text: &str) -> DriverErrorKind {
    let text = text.to_lowercase();
    DRIVER_KIND_NEEDLES
        .iter()
        .find_map(|&(needle, kind)| text.contains(needle).then_some(kind))
        .unwrap_or(DriverErrorKind::Other)
}

type ErrorRebuilder = fn(&str) -> SeleniumBaseError;

/// Simple one-argument error categories reconstructed directly from their
/// trailing message text.
const SIMPLE_REBUILDERS: &[(&str, ErrorRebuilder)] = &[
    ("stale_element", |rest| {
        SeleniumBaseError::stale_element(rest)
    }),
    ("invalid_selector", |rest| {
        SeleniumBaseError::from(ErrorKind::InvalidSelector(rest.to_owned()))
    }),
    ("wait_timeout", |rest| {
        SeleniumBaseError::wait_timeout(rest, None)
    }),
    ("browser_disconnected", |rest| {
        SeleniumBaseError::browser_disconnected(rest)
    }),
    ("session_not_started", |_| {
        SeleniumBaseError::session_not_started()
    }),
    ("webdriver", |rest| {
        SeleniumBaseError::from(ErrorKind::WebDriver(DriverError::new(
            driver_kind_of(rest),
            rest,
        )))
    }),
    ("cdp_driver", |rest| SeleniumBaseError::cdp_driver(rest)),
    ("playwright", |rest| SeleniumBaseError::playwright(rest)),
    ("stealth", |rest| SeleniumBaseError::stealth(rest)),
    ("io", |rest| {
        SeleniumBaseError::from(std::io::Error::new(io_kind(rest), rest.to_owned()))
    }),
    ("json", |rest| SeleniumBaseError::from(json_error(rest))),
    ("invalid_config", |rest| {
        SeleniumBaseError::invalid_config(rest)
    }),
    ("assertion_failed", |rest| {
        SeleniumBaseError::assertion_failed(rest)
    }),
    ("unsupported", |rest| SeleniumBaseError::unsupported(rest)),
    ("gui", |rest| SeleniumBaseError::gui(rest)),
    ("screenshot", |rest| SeleniumBaseError::screenshot(rest)),
    ("pdf", |rest| SeleniumBaseError::pdf(rest)),
    ("authentication", |rest| {
        SeleniumBaseError::authentication(rest)
    }),
    ("python_migration", |rest| {
        SeleniumBaseError::python_migration(rest)
    }),
    ("test_lifecycle", |rest| {
        SeleniumBaseError::test_lifecycle(rest)
    }),
    ("database", |rest| SeleniumBaseError::database(rest)),
    ("plugin", |rest| SeleniumBaseError::plugin("", rest)),
];

/// Reconstructs categories whose message format holds multiple structured fields.
fn rebuild_structured(category: &str, rest: &str) -> Option<SeleniumBaseError> {
    use SeleniumBaseError as E;
    Some(match category {
        "element_not_found" => {
            let selector = rest
                .rsplit_once(" (strategy: ")
                .map_or(rest, |(selector, _)| selector);
            E::element_not_found(selector)
        }
        "element_not_interactable" => {
            let (selector, reason) = rest
                .rsplit_once(" (")
                .map_or((rest, ""), |(selector, reason)| {
                    (selector, reason.trim_end_matches(')'))
                });
            E::element_not_interactable(selector, reason)
        }
        "strict_mode_violation" => {
            let (selector, count) = rest.rsplit_once(" matched ").unwrap_or((rest, ""));
            let count = count
                .trim_end_matches(" elements")
                .trim()
                .parse()
                .unwrap_or_else(|error| {
                    tracing::debug!(%error, raw = %count, "failed to parse strict_mode_violation count");
                    2
                });
            E::strict_mode_violation(selector, count)
        }
        "browser_launch" | "patcher" | "download" => {
            let (target, after) = quoted(rest);
            let reason = after.trim_start_matches(':').trim();
            match category {
                "browser_launch" => E::browser_launch(target, reason),
                "patcher" => E::patcher(target, reason),
                _ => E::download(target, reason),
            }
        }
        "navigation" | "mcp" => {
            let (target, after) = quoted(rest);
            let reason = after.trim().trim_start_matches("failed:").trim();
            if category == "navigation" {
                E::navigation(target, reason)
            } else {
                E::mcp(target, reason)
            }
        }
        "network" => rebuild_network(rest),
        "parse" => {
            let (expected, input) = rest.split_once(", got '").unwrap_or((rest, ""));
            E::parse(input.trim_end_matches('\''), expected)
        }
        _ => return None,
    })
}

fn rebuild_network(rest: &str) -> SeleniumBaseError {
    let (url, after) = quoted(rest);
    let after = after.trim().trim_start_matches("failed").trim();
    let (status, reason) = after
        .strip_prefix('(')
        .and_then(|inner| inner.split_once("):"))
        .map_or((0, after), |(status, reason)| {
            let code = status.trim().parse().unwrap_or_else(|error| {
                tracing::debug!(%error, raw = %status, "failed to parse network status code");
                0
            });
            (code, reason.trim())
        });
    SeleniumBaseError::network(url, status, reason)
}

/// The error of `category` that `rest` (the message after the category's
/// prefix) describes, or `None` for a category the library does not have.
///
/// Parts the message does not carry are left empty or generic, so the hint the
/// library writes for them is the general one.
pub(super) fn rebuild(category: &str, rest: &str) -> Option<SeleniumBaseError> {
    let rest = rest.trim();
    if let Some((_, build)) = SIMPLE_REBUILDERS.iter().find(|(name, _)| *name == category) {
        return Some(build(rest));
    }
    rebuild_structured(category, rest)
}

/// The kind of I/O error a message describes, for the hint that depends on it.
fn io_kind(message: &str) -> std::io::ErrorKind {
    use std::io::ErrorKind;
    let lower = message.to_lowercase();
    [
        ("no such file", ErrorKind::NotFound),
        ("not found", ErrorKind::NotFound),
        ("permission denied", ErrorKind::PermissionDenied),
        ("file exists", ErrorKind::AlreadyExists),
        ("already exists", ErrorKind::AlreadyExists),
        ("timed out", ErrorKind::TimedOut),
        ("connection refused", ErrorKind::ConnectionRefused),
        ("broken pipe", ErrorKind::BrokenPipe),
    ]
    .into_iter()
    .find(|(text, _)| lower.contains(text))
    .map_or(ErrorKind::Other, |(_, kind)| kind)
}

/// A JSON error at the line and column a message names (`line 3 column 7`),
/// or at the start when it names none, so the hint quotes the right place.
#[expect(
    clippy::expect_used,
    reason = "the input ends in a lone closing brace, which never parses: this is how serde_json's error is built"
)]
pub(super) fn json_error(message: &str) -> serde_json::Error {
    let number_after = |label: &str| {
        message
            .split_once(label)
            .and_then(|(_, rest)| {
                rest.trim_start()
                    .split(|c: char| !c.is_ascii_digit())
                    .next()
                    .and_then(|digits| digits.parse::<usize>().ok())
            })
            .filter(|n| (1..=100_000).contains(n))
    };
    let line = number_after("line").unwrap_or(1);
    let column = number_after("column").unwrap_or(1);
    let input = format!("{}{}}}", "\n".repeat(line - 1), " ".repeat(column - 1));
    serde_json::from_str::<Value>(&input).expect_err("a lone closing brace is not JSON")
}

/// The sample message for a category given without text.
pub(super) fn placeholder(category: &str) -> &'static str {
    match category {
        "element_not_found" | "element_not_interactable" | "stale_element" | "invalid_selector" => {
            "<selector>"
        }
        "strict_mode_violation" => "<selector> matched 2 elements",
        "browser_launch" | "patcher" => "'<path>': <reason>",
        "navigation" => "'<url>' failed: <reason>",
        "network" => "'<url>' failed (0): <reason>",
        "download" => "'<url>': <reason>",
        "mcp" => "'<tool>' failed: <reason>",
        _ => "<details>",
    }
}

/// The category the text of `message` starts as, searched for anywhere in it
/// so a report that wraps the error (`click_element failed: element not
/// found: ...`) still counts. The earliest match wins.
pub(super) fn classify(message: &str) -> Option<(&'static str, &str)> {
    let from_library = CATEGORIES.iter().filter_map(|(category, prefix)| {
        message.find(prefix).map(|at| (at, *category, prefix.len()))
    });
    let from_server = TOOL_KINDS
        .iter()
        .filter_map(|(kind, prefix, _)| message.find(prefix).map(|at| (at, *kind, 0)));
    from_library
        .chain(from_server)
        .min_by_key(|(at, _, _)| *at)
        .map(|(at, category, length)| {
            let rest = message[at + length..].lines().next().unwrap_or_default();
            (category, rest)
        })
}

/// `markdown` of the common-problems page without the page components:
/// `<Step title="x">` becomes a line `- x`, other component tags go.
pub(super) fn plain(markdown: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut in_code = false;
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_code = !in_code;
        }
        let tag = !in_code
            && trimmed.starts_with('<')
            && trimmed.ends_with('>')
            && trimmed
                .trim_start_matches("</")
                .trim_start_matches('<')
                .starts_with(|c: char| c.is_ascii_uppercase());
        if tag {
            if let Some(title) = trimmed
                .split_once("title=\"")
                .and_then(|(_, rest)| rest.split_once('"'))
                .map(|(title, _)| title)
                .filter(|_| trimmed.starts_with("<Step"))
            {
                lines.push(format!("- {title}"));
            }
            continue;
        }
        if trimmed.is_empty() && lines.last().is_some_and(String::is_empty) {
            continue;
        }
        lines.push(line.to_owned());
    }
    lines.join("\n").trim().to_owned()
}

/// The section `heading` of the common-problems page.
pub(super) fn docs_section(heading: &str) -> Option<Value> {
    let marker = format!("## {heading}");
    let mut lines = COMMON_PROBLEMS.lines();
    lines.find(|line| *line == marker)?;
    let body: Vec<&str> = lines.take_while(|line| !line.starts_with("## ")).collect();
    Some(json!({ "heading": heading, "text": cut(&plain(&body.join("\n")), 3000) }))
}

/// The answer for an error: from its `message`, or from a `category` alone.
pub(super) fn explain(message: Option<&str>, category: Option<&str>) -> Value {
    let recognized = match (message, category) {
        (Some(message), Some(category)) => {
            // The category is the caller's; the text only supplies the details.
            let rest = classify(message)
                .filter(|(found, _)| *found == category)
                .map_or(message, |(_, rest)| rest);
            Some((category, rest, true))
        }
        (Some(message), None) => classify(message).map(|(category, rest)| (category, rest, true)),
        (None, Some(category)) => Some((category, placeholder(category), false)),
        (None, None) => None,
    };
    let Some((category, rest, specific)) = recognized else {
        return json!({
            "recognized": false,
            "message": message.map(|text| cut(text, MAX_ECHO)),
            "advice": "This text does not start like any error of this library or of an MCP \
                       server. Give the error exactly as printed, or a category.",
            "known_categories": ALL_CATEGORIES.as_slice(),
            "docs": [docs_section("Reading an error")],
        });
    };

    if let Some((kind, _, advice)) = TOOL_KINDS.iter().find(|(kind, _, _)| *kind == category) {
        return json!({
            "recognized": true,
            "category": kind,
            "origin": "the MCP server, not the library",
            "hint": advice,
            "docs": docs_headings(kind).iter().filter_map(|h| docs_section(h)).collect::<Vec<_>>(),
        });
    }
    let Some(error) = rebuild(category, rest) else {
        return json!({
            "recognized": false,
            "message": message.map(|text| cut(text, MAX_ECHO)),
            "advice": format!("{category:?} is not a category of this library."),
            "known_categories": ALL_CATEGORIES.as_slice(),
        });
    };

    let exit_code = error.exit_code();
    let name = error.category();
    let hint = error.hint();
    let transient = error.is_transient();
    let steps = FailureReport::new(
        "explain_error",
        &Map::new(),
        &ToolError::Failed(error),
        None,
        &|_| true,
    )
    .next_steps;
    let docs: Vec<Value> = docs_headings(category)
        .iter()
        .filter_map(|heading| docs_section(heading))
        .collect();
    let mut answer = json!({
        "recognized": true,
        "category": name,
        "from": if message.is_some() { "message" } else { "category" },
        "specific": specific,
        "hint": hint,
        "transient": transient,
        "exit_code": exit_code,
        "exit_meaning": EXIT_MEANING
            .iter()
            .find(|(code, _)| *code == exit_code)
            .map(|(_, meaning)| *meaning),
        "next_steps_with_a_browser_server": steps,
        "docs": docs,
    });
    if !specific {
        answer["note"] = Value::from(
            "This is the general advice for the category. Give the error text as `message` for \
             advice that names your selector, URL or path.",
        );
    }
    answer
}

pub(super) fn explain_error(args: &Args) -> Result<Output, ToolError> {
    let message = nonempty(args, "message")?;
    let category = args.choice("category", &ALL_CATEGORIES, "")?;
    let category = Some(category).filter(|category| !category.is_empty());
    if message.is_none() && category.is_none() {
        return Err(ToolError::invalid(
            "message",
            "give the error text, or a category",
        ));
    }
    if message.is_some_and(|text| text.len() > MAX_TEXT_BYTES) {
        return Err(ToolError::invalid(
            "message",
            format!("larger than {MAX_TEXT_BYTES} bytes; give the error line"),
        ));
    }
    json_output(explain(message, category))
}
