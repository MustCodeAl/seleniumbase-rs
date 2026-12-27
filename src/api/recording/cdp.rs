//! The pure CDP generator of the action recorder.
//!
//! `ActionRecorder::to_rust_script`
//! writes a recording as `BaseCase` calls for the WebDriver engine. This module
//! writes the same recording as `Page` and `Locator` calls for the pure CDP
//! engine (`sb_cdp`), which is what Python's `--rec-sb-cdp`
//! does with `sb_cdp` calls.
//!
//! Every selector and value goes into the program as a Rust string literal
//! (`{:?}`), so recorded text can never become code. An action the pure CDP
//! engine has no call for is written as a `// skipped:` comment that says what
//! it was, as Python comments out the action.

use std::collections::BTreeSet;

use super::command::{CommandError, RecordedCommand};
use super::rust_code::{captcha_note, rust_call};
use super::types::{RecordedAction, SECRET_PLACEHOLDER, SECRET_VARIABLE, line, literal};

/// A recorded action as pure CDP code.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct CdpCall {
    /// The statements, one per line, without indentation.
    pub(super) lines: Vec<String>,
    /// The names the statements use from `seleniumbase_rs::sb_cdp`, besides
    /// `Browser` and `LaunchOptions`, which every program uses.
    pub(super) imports: Vec<&'static str>,
}

impl CdpCall {
    /// One statement that needs no import.
    fn statement(text: impl Into<String>) -> Self {
        Self::statements([text.into()])
    }

    /// Several statements that need no import.
    fn statements(lines: impl IntoIterator<Item = String>) -> Self {
        Self {
            lines: lines.into_iter().collect(),
            imports: Vec::new(),
        }
    }

    /// One statement that uses `import` from `sb_cdp`.
    fn importing(text: String, import: &'static str) -> Self {
        Self {
            lines: vec![text],
            imports: vec![import],
        }
    }
}

/// The longest pause a generated `sleep` is allowed: `Duration::from_secs_f64`
/// panics on a value it cannot hold, and a recording is not a place to find
/// that out.
const LONGEST_SLEEP_SECONDS: f64 = 1.0e9;

/// The `OffsetFrom` value a recorded `center` flag is written as.
fn offset_from(center: bool) -> &'static str {
    if center {
        "OffsetFrom::Center"
    } else {
        "OffsetFrom::TopLeft"
    }
}

/// `page.locator(<selector>)` with the selector as a string literal.
fn locator(selector: &str) -> String {
    format!("page.locator({})", literal(selector))
}

/// How an action's arguments go into its pure CDP statement, with the text of
/// its row in [`STATEMENTS`].
enum Form {
    /// The text is the statement.
    Plain,
    /// The text is the statement, which uses `Scroll`.
    Scrolling,
    /// `page.<text>(<target>).await?;`
    OnPage,
    /// `page.locator(<target>).<text>.await?;`
    OnTarget,
    /// `page.locator(<target>).<text>(<value>).await?;`
    WithValue,
    /// A click on the link whose text is the target; the text is the selector's
    /// prefix.
    Link,
    /// `page.locator(<target>).wait_for(State::<text>).await?;`
    Wait,
    /// `page.locator(<target>).select_option(SelectBy::<text>(<value>)).await?;`
    Select,
}
use Form::{Link, OnPage, OnTarget, Plain, Scrolling, Select, Wait, WithValue};

/// The actions whose statement follows from one row: their names, how the
/// arguments go in, and the text the form uses.
fn row(command: &RecordedCommand) -> Option<(Form, &'static str, &str, &str)> {
    use RecordedCommand as C;
    Some(match command {
        C::Open { url } | C::Goto { url } | C::GotoIfNotUrl { url } => (OnPage, "goto", url, ""),
        C::Click { selector } | C::CdpClick { selector } | C::SlowClick { selector } => {
            (OnTarget, "click()", selector, "")
        }
        C::Hover { selector } => (OnTarget, "hover()", selector, ""),
        C::DoubleClick { selector } => (OnTarget, "double_click()", selector, ""),
        C::ContextClick { selector } => (OnTarget, "right_click()", selector, ""),
        C::Clear { selector } => (OnTarget, "clear()", selector, ""),
        C::Submit { selector } => (OnTarget, "submit()", selector, ""),
        C::ScrollIntoView { selector }
        | C::ScrollTo { selector }
        | C::SlowScrollTo { selector }
        | C::SmoothScrollTo { selector } => (OnTarget, "scroll_into_view()", selector, ""),
        C::CheckIfUnchecked { selector } => (OnTarget, "check()", selector, ""),
        C::UncheckIfChecked { selector } => (OnTarget, "uncheck()", selector, ""),
        // `Locator::type_text` empties the field and then types, as
        // `BaseCase::type_text` and Python's `sb.cdp.type` do.
        C::TypeText { selector, text } | C::UpdateText { selector, text } => {
            (WithValue, "type_text", selector, text)
        }
        // `Locator::send_keys` adds to what the field holds, as `BaseCase::add_text`
        // does. `type_text` here would empty the field first, so a recorded
        // `add_text` would erase what was there. `press_keys` is what Python's
        // recorder writes for typing into a field with `--uc`.
        C::AddText { selector, text } => (WithValue, "send_keys", selector, text),
        C::SendKeys { selector, keys } | C::PressKeys { selector, keys } => {
            (WithValue, "send_keys", selector, keys)
        }
        C::ClickLinkText { link_text } | C::ClickLink { link_text } => {
            (Link, "link=", link_text, "")
        }
        C::ClickPartialLinkText { link_text } | C::ClickPartialLink { link_text } => {
            (Link, "p_link=", link_text, "")
        }
        C::SelectOptionByText { selector, text } => (Select, "Text", selector, text),
        C::SelectOptionByValue { selector, value } => (Select, "Value", selector, value),
        C::WaitForElementVisible { selector } | C::WaitForElement { selector } => {
            (Wait, "Visible", selector, "")
        }
        C::WaitForElementPresent { selector } => (Wait, "Present", selector, ""),
        C::WaitForElementNotVisible { selector } => (Wait, "Hidden", selector, ""),
        C::WaitForElementAbsent { selector } => (Wait, "Absent", selector, ""),
        C::WaitForReadyStateComplete => (Plain, "page.wait_for_load().await?;", "", ""),
        C::AssertText { text, selector } | C::AssertTextVisible { text, selector } => {
            (WithValue, "expect().to_contain_text", selector, text)
        }
        C::AssertTextNotVisible { text, selector } => {
            (WithValue, "expect().not().to_contain_text", selector, text)
        }
        C::AssertExactText { text, selector } => {
            (WithValue, "expect().to_have_text", selector, text)
        }
        C::AssertExactTextNotVisible { text, selector } => {
            (WithValue, "expect().not().to_have_text", selector, text)
        }
        C::AssertTitle { title } => (OnPage, "expect().to_have_title", title, ""),
        C::AssertTitleContains { title } => (OnPage, "expect().to_contain_title", title, ""),
        C::AssertUrl { url } => (OnPage, "expect().to_have_url", url, ""),
        C::AssertUrlContains { url } => (OnPage, "expect().to_contain_url", url, ""),
        C::AssertElement { selector } => (OnTarget, "expect().to_be_visible()", selector, ""),
        C::AssertElementPresent { selector } => (OnTarget, "expect().to_exist()", selector, ""),
        C::AssertElementNotVisible { selector } => {
            (OnTarget, "expect().not().to_be_visible()", selector, "")
        }
        C::GoBack => (Plain, "page.back().await?;", "", ""),
        C::GoForward => (Plain, "page.forward().await?;", "", ""),
        C::Refresh => (Plain, "page.reload().await?;", "", ""),
        C::MaximizeWindow => (Plain, "page.window().maximize().await?;", "", ""),
        C::ScrollToBottom => (Scrolling, "page.scroll(Scroll::Bottom).await?;", "", ""),
        C::ScrollToTop => (Scrolling, "page.scroll(Scroll::Top).await?;", "", ""),
        C::DeleteAllCookies => (Plain, "page.cookies().clear().await?;", "", ""),
        C::ClearLocalStorage => (Plain, "page.local_storage().clear().await?;", "", ""),
        _ => return None,
    })
}

/// The pure CDP statements for `action`, or why there are none.
///
/// The reasons are the ones the `BaseCase` generator gives for an unknown
/// action or a missing or malformed argument. An action that exists but has no
/// pure CDP call says so and quotes the `BaseCase` call it was.
pub(super) fn cdp_call(action: &RecordedAction) -> Result<CdpCall, String> {
    let command = &action.command;
    if command
        .value()
        .is_some_and(|text| text.contains(SECRET_PLACEHOLDER))
    {
        return Err(format!(
            "{:?}: the text is a password; type it with the BaseCase program, which reads {}",
            command.name(),
            SECRET_VARIABLE
        ));
    }

    if let Some((form, text, target, value)) = row(command) {
        return Ok(row_call(form, text, target, value));
    }

    cdp_special_call(command)
}

fn row_call(form: Form, text: &str, target: &str, value: &str) -> CdpCall {
    match form {
        Plain => CdpCall::statement(text),
        Scrolling => CdpCall::importing(text.to_owned(), "Scroll"),
        OnPage => CdpCall::statement(format!("page.{text}({}).await?;", literal(target))),
        OnTarget => CdpCall::statement(format!("{}.{text}.await?;", locator(target))),
        WithValue => CdpCall::statement(format!(
            "{}.{text}({}).await?;",
            locator(target),
            literal(value)
        )),
        Link => {
            let selector = format!("{text}{target}");
            CdpCall::statement(format!("{}.click().await?;", locator(&selector)))
        }
        Wait => CdpCall::importing(
            format!("{}.wait_for(State::{text}).await?;", locator(target)),
            "State",
        ),
        Select => CdpCall::importing(
            format!(
                "{}.select_option(SelectBy::{text}({})).await?;",
                locator(target),
                literal(value)
            ),
            "SelectBy",
        ),
    }
}

/// Pure CDP statements for actions whose arguments need custom formatting or checks.
fn cdp_special_call(command: &RecordedCommand) -> Result<CdpCall, String> {
    use RecordedCommand as C;
    match command {
        C::SelectOptionByIndex { selector, index } => Ok(CdpCall::importing(
            format!(
                "{}.select_option(SelectBy::Index({index})).await?;",
                locator(selector)
            ),
            "SelectBy",
        )),
        C::DragAndDrop {
            source,
            destination,
        } => Ok(CdpCall::statement(format!(
            "{}.drag_to(&{}).await?;",
            locator(source),
            locator(destination)
        ))),
        C::DragAndDropWithOffset { selector, offset }
            if super::rust_code::parse_drag_offset(offset.as_deref()).is_some() =>
        {
            let (x, y) = super::rust_code::parse_drag_offset(offset.as_deref()).unwrap_or((0, 0));
            Ok(CdpCall::importing(
                format!(
                    "{{ let start = {}.center().await?; page.mouse().drag(start, Point::new(start.x + {x}.0, start.y + {y}.0)).await?; }}",
                    locator(selector)
                ),
                "Point",
            ))
        }
        C::AssertAttribute {
            selector,
            attribute,
            content,
        } => {
            let Some(content) = content else {
                return Err(CommandError::NotNameContent {
                    action: command.name().to_owned(),
                    value: attribute.clone(),
                }
                .to_string());
            };
            Ok(CdpCall::statement(format!(
                "{}.expect().to_have_attribute({}, {}).await?;",
                locator(selector),
                literal(attribute.trim()),
                literal(content.trim())
            )))
        }
        C::SetLocalStorageItem { key, value } => Ok(CdpCall::statement(format!(
            "page.local_storage().set({}, {}).await?;",
            literal(key),
            literal(value)
        ))),
        C::RemoveLocalStorageItem { key } => Ok(CdpCall::statement(format!(
            "page.local_storage().remove({}).await?;",
            literal(key)
        ))),
        C::ClickWithOffset {
            selector,
            x,
            y,
            center,
        } => {
            // The offset is a float; the whole numbers recorded are written as such.
            Ok(CdpCall::importing(
                format!(
                    "{}.click_with_offset({x}.0, {y}.0, {}).await?;",
                    locator(selector),
                    offset_from(*center)
                ),
                "OffsetFrom",
            ))
        }
        C::Captcha { provider } => Err(captcha_note(provider.as_deref(), "page.solve_captcha()")),
        C::Sleep { seconds } => {
            if !(0.0..=LONGEST_SLEEP_SECONDS).contains(seconds) {
                return Err(CommandError::NotSeconds {
                    action: command.name().to_owned(),
                    text: seconds.to_string(),
                }
                .to_string());
            }
            // `sleep` returns nothing, so there is no `?`.
            Ok(CdpCall::statement(format!(
                "tokio::time::sleep(std::time::Duration::from_secs_f64({seconds:?})).await;"
            )))
        }
        C::Malformed { error, .. } => Err(error.to_string()),
        _ => Err(match rust_call(command) {
            Ok(webdriver) => format!(
                "{}: no pure CDP call for this action; the WebDriver form is {webdriver}",
                command.name()
            ),
            // An unknown action, or one `BaseCase` cannot replay either.
            Err(reason) => reason,
        }),
    }
}

/// The whole program: the imports, `entry` (the attribute lines and the
/// `async fn name()` that start the function), and a body that launches a
/// browser, replays `actions` and closes it.
pub(super) fn program(actions: &[RecordedAction], entry: &str) -> String {
    let mut imports: BTreeSet<&'static str> = BTreeSet::from(["Browser", "LaunchOptions"]);
    let mut body = String::new();
    for action in actions {
        match cdp_call(action) {
            Ok(call) => {
                imports.extend(call.imports);
                for statement in &call.lines {
                    line(&mut body, statement);
                }
            }
            // The reasons quote text with `{:?}`, so a hostile name or selector
            // cannot end the comment.
            Err(reason) => line(&mut body, &format!("// skipped: {reason}")),
        }
    }
    let names = imports.into_iter().collect::<Vec<_>>().join(", ");
    format!(
        "use seleniumbase_rs::sb_cdp::{{{names}}};\nuse seleniumbase_rs::tokio;\n\n\
         {entry} -> Result<(), Box<dyn std::error::Error>> {{\n    \
         let browser = Browser::launch(LaunchOptions::builder().build()?).await?;\n    \
         let page = browser.default_page().await?;\n\
         {body}    browser.close().await?;\n    Ok(())\n}}\n"
    )
}
