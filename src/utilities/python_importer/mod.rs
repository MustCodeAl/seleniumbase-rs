//! Static migration of common SeleniumBase and Selenium Python tests to Rust.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::utilities::importer::pyconv;
use crate::utils::selectors::is_xpath_selector;

#[expect(
    clippy::expect_used,
    reason = "constant importer regex patterns: an invalid pattern is a bug, not an input error"
)]
fn compile_static_regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("importer regex must compile")
}

static RE_FIND_ASSIGN: LazyLock<Regex> = LazyLock::new(|| {
    compile_static_regex(
        r"^(?P<name>[A-Za-z_]\w*)\s*=\s*(?:driver|self\.driver)\.find_element\((?P<args>.+)\)$",
    )
});
static RE_DRIVER_GET: LazyLock<Regex> =
    LazyLock::new(|| compile_static_regex(r"^(?:driver|self\.driver)\.get\((?P<url>.+)\)$"));
static RE_ASSERT_TITLE_IN: LazyLock<Regex> = LazyLock::new(|| {
    compile_static_regex(r#"^assert\s+(?P<value>.+?)\s+in\s+(?:driver|self\.driver)\.title$"#)
});
static RE_ASSERT_TITLE_EQ: LazyLock<Regex> = LazyLock::new(|| {
    compile_static_regex(r#"^assert\s+(?:driver|self\.driver)\.title\s*==\s*(?P<value>.+)$"#)
});
static RE_FIND_CHAIN: LazyLock<Regex> = LazyLock::new(|| {
    compile_static_regex(
        r"^(?:driver|self\.driver)\.find_element\((?P<locator>.+)\)\.(?P<method>click|clear|submit|send_keys)\((?P<args>.*)\)$",
    )
});
static RE_VAR_ACTION: LazyLock<Regex> = LazyLock::new(|| {
    compile_static_regex(
        r"^(?P<name>[A-Za-z_]\w*)\.(?P<method>click|clear|submit|send_keys)\((?P<args>.*)\)$",
    )
});
static RE_VAR_READ: LazyLock<Regex> = LazyLock::new(|| {
    compile_static_regex(
        r"^(?:[A-Za-z_]\w*\s*=\s*)?(?P<name>[A-Za-z_]\w*)\.(?P<method>text|get_attribute)\s*(?:\((?P<args>.*)\))?$",
    )
});

/// Python API family used by the input file.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PythonSource {
    /// Detect the API family from imports and calls.
    #[default]
    Auto,
    /// Python SeleniumBase (`BaseCase`, `SB`, or `self` calls).
    SeleniumBase,
    /// Selenium WebDriver Python.
    Selenium,
}

/// Import configuration.
#[derive(Clone, Debug)]
pub struct ImportOptions {
    /// Python API family to assume, or [`PythonSource::Auto`] to detect from the source.
    pub source: PythonSource,
    /// Name of the generated Rust test function when the input has no named test.
    pub test_name: String,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            source: PythonSource::Auto,
            test_name: "imported_python_test".to_owned(),
        }
    }
}

pub use crate::utilities::importer::script_import_options::{ImportDiagnostic, ImportSeverity};

/// Generated Rust and diagnostics from one Python source file.
#[derive(Clone, Debug)]
pub struct ImportResult {
    /// Generated Rust test source code.
    pub rust: String,
    /// Warnings and errors collected for statements that could not be translated cleanly.
    pub diagnostics: Vec<ImportDiagnostic>,
    /// Python API family detected (or configured) for the input.
    pub detected_source: PythonSource,
}

impl ImportResult {
    /// Returns true when no error-level diagnostics were emitted.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        !self
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == ImportSeverity::Error)
    }
}

#[derive(Clone, Debug)]
enum Action {
    Open(String),
    Click(String),
    ClickLink(String),
    ClickPartialLink(String),
    Clear(String),
    Submit(String),
    AddText(String, String),
    AssertTitle(String),
    AssertTitleContains(String),
    GetText(String),
    GetAttribute(String, String),
    Maximize,
    Back,
    Forward,
    Refresh,
    Todo(usize, String),
}

#[derive(Clone, Debug)]
enum Locator {
    /// A selector `BaseCase` classifies itself: CSS or XPath.
    Selector(String),
    LinkText(String),
    PartialLinkText(String),
}

/// Converts common SeleniumBase or Selenium Python statements into a Rust test.
///
/// Dynamic Python, custom helpers, and unsupported locators remain visible as
/// source-located placeholder comments and diagnostics.
#[must_use]
pub fn import_python(source: &str, options: &ImportOptions) -> ImportResult {
    let detected_source = detect_source(source, options.source);
    if detected_source == PythonSource::SeleniumBase {
        let converted = pyconv::convert(source, &options.test_name);
        return ImportResult {
            rust: converted.rust,
            diagnostics: converted.diagnostics,
            detected_source,
        };
    }
    let mut diagnostics = Vec::new();
    let mut elements = HashMap::new();
    let mut actions = Vec::new();

    for (line, statement) in statements(source) {
        let trimmed = statement.trim();
        if should_ignore(trimmed) {
            continue;
        }

        match parse_selenium(trimmed, line, &mut elements) {
            ParseOutcome::Action(action) => actions.push(action),
            ParseOutcome::Element(name, locator) => {
                elements.insert(name, locator);
            }
            ParseOutcome::Ignored => {}
            ParseOutcome::Unsupported(message) => {
                diagnostics.push(ImportDiagnostic {
                    line,
                    severity: ImportSeverity::Warning,
                    message: message.clone(),
                });
                actions.push(Action::Todo(line, message));
            }
            ParseOutcome::Invalid(message) => {
                diagnostics.push(ImportDiagnostic {
                    line,
                    severity: ImportSeverity::Error,
                    message: message.clone(),
                });
                actions.push(Action::Todo(line, message));
            }
        }
    }

    ImportResult {
        rust: render_test(&options.test_name, &actions),
        diagnostics,
        detected_source,
    }
}

enum ParseOutcome {
    Action(Action),
    Element(String, Locator),
    Ignored,
    Unsupported(String),
    Invalid(String),
}

fn detect_source(source: &str, requested: PythonSource) -> PythonSource {
    if requested != PythonSource::Auto {
        return requested;
    }
    // The import line, not the word: a Selenium script can mention
    // `seleniumbase.io` in a URL.
    if source.contains("from seleniumbase")
        || source.contains("import seleniumbase")
        || source.contains("BaseCase")
        || source.contains("with SB(")
        || source.contains("playwright")
        || source.contains("sync_playwright")
        || source.contains("async_playwright")
    {
        PythonSource::SeleniumBase
    } else {
        PythonSource::Selenium
    }
}

fn should_ignore(statement: &str) -> bool {
    statement.is_empty()
        || statement.starts_with('#')
        || statement.starts_with("import ")
        || statement.starts_with("from ")
        || statement.starts_with('@')
        || statement.starts_with("def ")
        || statement.starts_with("class ")
        || statement.starts_with("with SB(")
        || statement == "pass"
}

fn parse_selenium(
    statement: &str,
    line: usize,
    elements: &mut HashMap<String, Locator>,
) -> ParseOutcome {
    if let Some(captures) = RE_FIND_ASSIGN.captures(statement) {
        let name = captures["name"].to_owned();
        return match parse_locator(&captures["args"]) {
            Ok(locator) => ParseOutcome::Element(name, locator),
            Err(message) => ParseOutcome::Invalid(message),
        };
    }

    if let Some(captures) = RE_DRIVER_GET.captures(statement) {
        return match python_string(&captures["url"]) {
            Some(url) => ParseOutcome::Action(Action::Open(url)),
            None => ParseOutcome::Invalid("driver.get() requires a string literal URL".to_owned()),
        };
    }

    if statement == "driver.maximize_window()" || statement == "self.driver.maximize_window()" {
        return ParseOutcome::Action(Action::Maximize);
    }
    if statement == "driver.back()" || statement == "self.driver.back()" {
        return ParseOutcome::Action(Action::Back);
    }
    if statement == "driver.forward()" || statement == "self.driver.forward()" {
        return ParseOutcome::Action(Action::Forward);
    }
    if statement == "driver.refresh()" || statement == "self.driver.refresh()" {
        return ParseOutcome::Action(Action::Refresh);
    }

    if let Some(captures) = RE_ASSERT_TITLE_IN.captures(statement) {
        return python_string(&captures["value"]).map_or_else(
            || ParseOutcome::Invalid("title assertion must use a string literal".to_owned()),
            |value| ParseOutcome::Action(Action::AssertTitleContains(value)),
        );
    }
    if let Some(captures) = RE_ASSERT_TITLE_EQ.captures(statement) {
        return python_string(&captures["value"]).map_or_else(
            || ParseOutcome::Invalid("title assertion must use a string literal".to_owned()),
            |value| ParseOutcome::Action(Action::AssertTitle(value)),
        );
    }

    if let Some(captures) = RE_FIND_CHAIN.captures(statement) {
        return selenium_element_action(
            parse_locator(&captures["locator"]),
            &captures["method"],
            &captures["args"],
        );
    }

    if let Some(captures) = RE_VAR_ACTION.captures(statement) {
        let Some(locator) = elements.get(&captures["name"]).cloned() else {
            return ParseOutcome::Unsupported(format!(
                "element variable '{}' was not created by a supported find_element call",
                &captures["name"]
            ));
        };
        return selenium_element_action(Ok(locator), &captures["method"], &captures["args"]);
    }

    if let Some(captures) = RE_VAR_READ.captures(statement) {
        let Some(locator) = elements.get(&captures["name"]).cloned() else {
            return ParseOutcome::Unsupported(format!(
                "element variable '{}' was not created by a supported find_element call",
                &captures["name"]
            ));
        };
        return match (locator, &captures["method"]) {
            (Locator::Selector(css), "text") => ParseOutcome::Action(Action::GetText(css)),
            (Locator::Selector(css), "get_attribute") => match python_string(&captures["args"]) {
                Some(attr) => ParseOutcome::Action(Action::GetAttribute(css, attr)),
                None => ParseOutcome::Invalid(
                    "get_attribute() requires a string literal attribute name".to_owned(),
                ),
            },
            _ => ParseOutcome::Unsupported(
                "this read operation is only supported for element variables with a CSS or XPath locator".to_owned(),
            ),
        };
    }

    if statement.starts_with("driver.quit(")
        || statement.starts_with("driver.close(")
        || statement.starts_with("self.driver.quit(")
    {
        return ParseOutcome::Ignored;
    }

    ParseOutcome::Unsupported(format!(
        "unsupported Selenium statement at line {line}: {}",
        one_line(statement)
    ))
}

fn selenium_element_action(
    locator: Result<Locator, String>,
    method: &str,
    args: &str,
) -> ParseOutcome {
    let locator = match locator {
        Ok(locator) => locator,
        Err(message) => return ParseOutcome::Invalid(message),
    };
    match (locator, method) {
        (Locator::Selector(css), "click") => ParseOutcome::Action(Action::Click(css)),
        (Locator::LinkText(text), "click") => ParseOutcome::Action(Action::ClickLink(text)),
        (Locator::PartialLinkText(text), "click") => {
            ParseOutcome::Action(Action::ClickPartialLink(text))
        }
        (Locator::Selector(css), "clear") => ParseOutcome::Action(Action::Clear(css)),
        (Locator::Selector(css), "submit") => ParseOutcome::Action(Action::Submit(css)),
        // Selenium's `send_keys` adds to what is in the field.
        (Locator::Selector(css), "send_keys") => match python_string(args) {
            Some(text) => ParseOutcome::Action(Action::AddText(css, text)),
            None => ParseOutcome::Invalid(
                "send_keys() requires a string literal; key chords need manual migration"
                    .to_owned(),
            ),
        },
        (_, action) => ParseOutcome::Unsupported(format!(
            "locator is not supported for Selenium action '{action}'"
        )),
    }
}

fn parse_locator(input: &str) -> Result<Locator, String> {
    let args = split_args(input);
    if args.len() != 2 {
        return Err("find_element() must contain a By strategy and string literal".to_owned());
    }
    let value = python_string(args[1])
        .ok_or_else(|| "dynamic Selenium locators need manual migration".to_owned())?;
    let strategy = args[0].trim().rsplit('.').next().unwrap_or_default();
    match strategy {
        "CSS_SELECTOR" => Ok(Locator::Selector(value)),
        "ID" => Ok(Locator::Selector(format!(
            r#"[id="{}"]"#,
            css_escape(&value)
        ))),
        "NAME" => Ok(Locator::Selector(format!(
            r#"[name="{}"]"#,
            css_escape(&value)
        ))),
        "CLASS_NAME" if !value.chars().any(char::is_whitespace) => {
            Ok(Locator::Selector(format!(".{}", css_escape(&value))))
        }
        "TAG_NAME" => Ok(Locator::Selector(value)),
        // `BaseCase` takes XPath as it is; converting it to CSS would refuse
        // every XPath CSS cannot say.
        "XPATH" if is_xpath_selector(&value) => Ok(Locator::Selector(value)),
        "XPATH" => Err(format!(
            "XPath '{value}' does not start with '/', './', '../' or '(', so BaseCase would read it as CSS"
        )),
        "LINK_TEXT" => Ok(Locator::LinkText(value)),
        "PARTIAL_LINK_TEXT" => Ok(Locator::PartialLinkText(value)),
        _ => Err(format!(
            "unsupported Selenium locator strategy '{}'",
            args[0]
        )),
    }
}

fn statements(source: &str) -> Vec<(usize, Cow<'_, str>)> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut start_line = 1;
    let mut depth = 0_i32;
    let mut quote = None;
    let mut escaped = false;

    for (index, line) in source.lines().enumerate() {
        // A `#` outside a string starts a comment. What follows it is prose,
        // so an apostrophe there must not open a string that swallows the
        // lines after it.
        let mut code_end = line.len();
        for (at, character) in line.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if character == '\\' && quote.is_some() {
                escaped = true;
                continue;
            }
            if matches!(character, '\'' | '"') {
                if quote == Some(character) {
                    quote = None;
                } else if quote.is_none() {
                    quote = Some(character);
                }
                continue;
            }
            if quote.is_none() {
                match character {
                    '#' => {
                        code_end = at;
                        break;
                    }
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth -= 1,
                    _ => {}
                }
            }
        }
        let trimmed = line[..code_end].trim();
        if current.is_empty() && depth <= 0 && quote.is_none() {
            result.push((index + 1, Cow::Borrowed(trimmed)));
            depth = 0;
            continue;
        }
        if current.is_empty() {
            start_line = index + 1;
        } else {
            current.push(' ');
        }
        current.push_str(trimmed);
        if depth <= 0 && quote.is_none() {
            result.push((start_line, Cow::Owned(std::mem::take(&mut current))));
            depth = 0;
        }
    }
    if !current.trim().is_empty() {
        result.push((start_line, Cow::Owned(current)));
    }
    result
}

fn split_args(input: &str) -> Vec<&str> {
    let mut args = Vec::new();
    let mut start = 0;
    let mut depth = 0_i32;
    let mut quote = None;
    let mut escaped = false;
    for (at, character) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' && quote.is_some() {
            escaped = true;
            continue;
        }
        if matches!(character, '\'' | '"') {
            if quote == Some(character) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(character);
            }
            continue;
        }
        if quote.is_none() {
            match character {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    args.push(input[start..at].trim());
                    start = at + character.len_utf8();
                }
                _ => {}
            }
        }
    }
    let tail = input[start..].trim();
    if !tail.is_empty() {
        args.push(tail);
    }
    args
}

fn python_string(input: &str) -> Option<String> {
    let input = input.trim();
    let input = input
        .strip_prefix('r')
        .or_else(|| input.strip_prefix('u'))
        .unwrap_or(input);
    let quote = input.chars().next()?;
    if !matches!(quote, '\'' | '"') || !input.ends_with(quote) || input.len() < 2 {
        return None;
    }
    let inner = &input[1..input.len() - 1];
    if !inner.contains('\\') {
        return Some(inner.to_owned());
    }
    let mut output = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            output.push(character);
            continue;
        }
        let escaped = chars.next()?;
        output.push(match escaped {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '\\' => '\\',
            '\'' => '\'',
            '"' => '"',
            other => other,
        });
    }
    Some(output)
}

fn render_test(test_name: &str, actions: &[Action]) -> String {
    let lines: Vec<String> = actions.iter().map(render_action).collect();
    pyconv::render_lines(test_name, &lines)
}

fn render_action(action: &Action) -> String {
    match action {
        Action::Open(url) => format!("sb.open({url:?}).await?;"),
        Action::Click(css) => format!("sb.click({css:?}).await?;"),
        Action::ClickLink(text) => format!("sb.click_link_text({text:?}).await?;"),
        Action::ClickPartialLink(text) => {
            format!("sb.click_partial_link_text({text:?}).await?;")
        }
        Action::Clear(css) => format!("sb.clear({css:?}).await?;"),
        Action::Submit(css) => format!("sb.submit({css:?}).await?;"),
        Action::AddText(css, text) => format!("sb.add_text({css:?}, {text:?}).await?;"),
        Action::AssertTitle(title) => format!("sb.assert_title({title:?}).await?;"),
        Action::AssertTitleContains(title) => {
            format!("sb.assert_title_contains({title:?}).await?;")
        }
        Action::GetText(css) => format!("let _text = sb.text({css:?}).await?;"),
        Action::GetAttribute(css, attr) => {
            format!("let _value = sb.attribute({css:?}, {attr:?}).await?;")
        }
        Action::Maximize => "sb.maximize_window().await?;".to_owned(),
        Action::Back => "sb.go_back().await?;".to_owned(),
        Action::Forward => "sb.go_forward().await?;".to_owned(),
        Action::Refresh => "sb.refresh().await?;".to_owned(),
        Action::Todo(line, message) => {
            format!("// TODO(source line {line}): {}", one_line(message))
        }
    }
}

fn css_escape(value: &str) -> Cow<'_, str> {
    if !value.contains(['\\', '"']) {
        return Cow::Borrowed(value);
    }
    let mut escaped = String::with_capacity(value.len() + 4);
    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str(r"\\"),
            '"' => escaped.push_str(r#"\""#),
            other => escaped.push(other),
        }
    }
    Cow::Owned(escaped)
}

fn one_line(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for (idx, word) in value.split_whitespace().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

// Compile check. `cargo test --doc --features testing` builds what the importer
// writes for the Python examples exactly as a user's crate would, so a mapping
// that drifts from the API fails here. Each golden is a module of its own, as
// every file is a test target. The Python files are beside them, and
// `pyconv::tests` checks that the importer still writes these goldens.
#[cfg(all(doctest, feature = "testing"))]
#[doc = concat!(
    "```no_run,test_harness\n",
    "mod handle_alert_test {\n",
    include_str!("../../../tests/golden/import_python/handle_alert_test.rs.golden"),
    "}\n",
    "mod iframe_tests {\n",
    include_str!("../../../tests/golden/import_python/iframe_tests.rs.golden"),
    "}\n",
    "mod my_first_test {\n",
    include_str!("../../../tests/golden/import_python/my_first_test.rs.golden"),
    "}\n",
    "mod raw_basic_cdp {\n",
    include_str!("../../../tests/golden/import_python/raw_basic_cdp.rs.golden"),
    "}\n",
    "mod raw_cdp_swag {\n",
    include_str!("../../../tests/golden/import_python/raw_cdp_swag.rs.golden"),
    "}\n",
    "mod raw_cdp_tabs {\n",
    include_str!("../../../tests/golden/import_python/raw_cdp_tabs.rs.golden"),
    "}\n",
    "mod raw_cdp_xpath {\n",
    include_str!("../../../tests/golden/import_python/raw_cdp_xpath.rs.golden"),
    "}\n",
    "mod raw_demo_site {\n",
    include_str!("../../../tests/golden/import_python/raw_demo_site.rs.golden"),
    "}\n",
    "mod raw_drag_and_drop {\n",
    include_str!("../../../tests/golden/import_python/raw_drag_and_drop.rs.golden"),
    "}\n",
    "mod shadow_root_test {\n",
    include_str!("../../../tests/golden/import_python/shadow_root_test.rs.golden"),
    "}\n",
    "mod test_assert_elements {\n",
    include_str!("../../../tests/golden/import_python/test_assert_elements.rs.golden"),
    "}\n",
    "mod test_checkboxes {\n",
    include_str!("../../../tests/golden/import_python/test_checkboxes.rs.golden"),
    "}\n",
    "mod test_coffee_cart {\n",
    include_str!("../../../tests/golden/import_python/test_coffee_cart.rs.golden"),
    "}\n",
    "mod test_contains_selector {\n",
    include_str!("../../../tests/golden/import_python/test_contains_selector.rs.golden"),
    "}\n",
    "mod test_cycle_elements {\n",
    include_str!("../../../tests/golden/import_python/test_cycle_elements.rs.golden"),
    "}\n",
    "mod test_deferred_asserts {\n",
    include_str!("../../../tests/golden/import_python/test_deferred_asserts.rs.golden"),
    "}\n",
    "mod test_demo_site {\n",
    include_str!("../../../tests/golden/import_python/test_demo_site.rs.golden"),
    "}\n",
    "mod test_double_click {\n",
    include_str!("../../../tests/golden/import_python/test_double_click.rs.golden"),
    "}\n",
    "mod test_drag_and_drop {\n",
    include_str!("../../../tests/golden/import_python/test_drag_and_drop.rs.golden"),
    "}\n",
    "mod test_highlight_elements {\n",
    include_str!("../../../tests/golden/import_python/test_highlight_elements.rs.golden"),
    "}\n",
    "mod test_select_options {\n",
    include_str!("../../../tests/golden/import_python/test_select_options.rs.golden"),
    "}\n",
    "mod test_shadow_dom {\n",
    include_str!("../../../tests/golden/import_python/test_shadow_dom.rs.golden"),
    "}\n",
    "mod test_simple_login {\n",
    include_str!("../../../tests/golden/import_python/test_simple_login.rs.golden"),
    "}\n",
    "mod test_tinymce {\n",
    include_str!("../../../tests/golden/import_python/test_tinymce.rs.golden"),
    "}\n",
    "mod test_todomvc {\n",
    include_str!("../../../tests/golden/import_python/test_todomvc.rs.golden"),
    "}\n",
    "mod test_url_asserts {\n",
    include_str!("../../../tests/golden/import_python/test_url_asserts.rs.golden"),
    "}\n",
    "mod test_window_switching {\n",
    include_str!("../../../tests/golden/import_python/test_window_switching.rs.golden"),
    "}\n",
    "mod xpath_test {\n",
    include_str!("../../../tests/golden/import_python/xpath_test.rs.golden"),
    "}\n",
    "fn main() {}\n```"
)]
struct ImportGoldensCompile;

#[cfg(test)]
mod tests;
