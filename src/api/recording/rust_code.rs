//! Rust `BaseCase` call emitter for [`RecordedCommand`].

use super::command::{ALIASES, CALLABLE_NAMES, CommandError, RecordedCommand};
use super::types::{literal, text_argument};

/// The known action closest to a mistyped `name`, if one is a small edit away.
fn closest_action(name: &str) -> Option<&'static str> {
    let allowed = (name.chars().count() / 3).clamp(1, 3);
    CALLABLE_NAMES
        .iter()
        .copied()
        .chain(ALIASES.iter().map(|(alias, _)| *alias))
        .map(|known| (edit_distance(name, known), known))
        .filter(|(distance, _)| *distance <= allowed)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, known)| known)
}

/// The number of single-character insertions, deletions and substitutions that
/// turn `a` into `b`.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if ca == *cb {
                diagonal
            } else {
                1 + diagonal.min(above).min(row[j])
            };
            diagonal = above;
        }
    }
    row[b.len()]
}

/// What every generator writes, after `// skipped:`, for a `captcha` action:
/// there is no call to write, and the person is told how to go on. `solver` is
/// the call that tries the widget in the form being written.
pub(crate) fn captcha_note(provider: Option<&str>, solver: &str) -> String {
    // The provider comes from the page; only its letters can reach a comment.
    let provider: String = provider
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let provider = if provider.is_empty() {
        String::new()
    } else {
        format!(" ({provider})")
    };
    format!("captcha{provider}: solve it by hand or use {solver}")
}

/// Query parameters a site writes anew for each visit. An address recorded
/// with them may answer differently, or be refused, when it is opened again.
const VOLATILE_QUERY: [&str; 9] = [
    "ei", "sxsrf", "ved", "gs_lp", "gs_lcrp", "sca_esv", "sca_upv", "uact", "iflsig",
];

/// A note to write after the call that opens `url`, if the address is one that
/// a replay may not get through: Google's `/sorry/` bot check, or an address
/// with query parameters that change at every visit. Python records both
/// as they are seen (it cuts a search address at the first `&` only when a
/// click or Enter led to it), so the address stays and the note says why it
/// may fail.
fn url_note(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (location, query) = rest.split_once('?').unwrap_or((rest, ""));
    let path = location.find('/').map_or("", |at| &location[at..]);
    let query = query.split('#').next().unwrap_or("");
    let mut names: Vec<&str> = Vec::new();
    for pair in query.split('&') {
        let name = pair.split('=').next().unwrap_or("");
        if VOLATILE_QUERY.contains(&name) && !names.contains(&name) {
            names.push(name);
        }
    }
    let mut notes: Vec<String> = Vec::new();
    if path.starts_with("/sorry/") {
        notes.push(
            "a bot-check page (/sorry/): its address works once, so a replay cannot get past it"
                .to_owned(),
        );
    }
    if !names.is_empty() {
        notes.push(format!(
            "the query has parameters that change at every visit ({}); remove them if the page refuses a replay",
            names.join(", ")
        ));
    }
    (!notes.is_empty()).then(|| format!(" // note: {}", notes.join("; ")))
}

/// Why an action that is known has no call: `name: reason`.
fn no_call(name: &str, reason: &str) -> String {
    format!("{name}: {reason}")
}

/// Two arguments formatted as `"first", "second"` with `second` passing through
/// [`text_argument`] so recorded secrets become `env_or_literal` lookups.
fn two_secret_parts(command: &RecordedCommand) -> String {
    let (first, second) = command.parts();
    format!(
        "{}, {}",
        literal(first.as_deref().unwrap_or("")),
        text_argument(second.as_deref().unwrap_or("")),
    )
}

/// First argument formatted as a Rust string literal.
fn one_part(command: &RecordedCommand) -> String {
    literal(command.parts().0.as_deref().unwrap_or(""))
}

/// Assertions whose Python and `BaseCase` signatures put `text` before `selector`.
fn text_first_parts(command: &RecordedCommand) -> String {
    let (selector, text) = command.parts();
    format!(
        "{}, {}",
        literal(text.as_deref().unwrap_or("")),
        literal(selector.as_deref().unwrap_or("")),
    )
}

/// Parses a recorded `"x, y"` integer offset pair when present.
pub(crate) fn parse_drag_offset(offset: Option<&str>) -> Option<(i64, i64)> {
    let raw = offset?;
    let (left, right) = raw.split_once(',')?;
    let x = left.trim().parse::<i64>().ok()?;
    let y = right.trim().parse::<i64>().ok()?;
    Some((x, y))
}

/// The line of Rust that replays `command`, or why there is none.
/// Returns an explanation when `command` has no direct `BaseCase` Rust call.
fn unsupported_rust_call(command: &RecordedCommand, method: &str) -> Option<String> {
    use RecordedCommand as C;
    Some(match command {
        C::Captcha { provider } => captcha_note(provider.as_deref(), "sb.solve_captcha()"),
        C::DragAndDropWithOffset { offset, .. }
            if parse_drag_offset(offset.as_deref()).is_none() =>
        {
            no_call(
                method,
                "the recording keeps the selector but not the offset",
            )
        }
        C::DownloadFile { .. } => no_call(
            method,
            "a recorded download does not say which folder the file went to",
        ),
        C::SaveAsPdfToLogs => no_call(
            method,
            "BaseCase::save_as_pdf_to_logs needs a file name, which the recording does not hold",
        ),
        C::SaveScreenshotToFolder { .. } => no_call(
            method,
            "BaseCase::save_screenshot takes a file name only, not a folder",
        ),
        C::Unknown { name, .. } => match closest_action(name) {
            Some(near) => format!("unknown action {name:?}; did you mean {near:?}?"),
            None => format!("unknown action {name:?}"),
        },
        C::Malformed { error, .. } => error.to_string(),
        _ => return None,
    })
}

/// Formats the argument list of a recorded command, returning `None` for
/// commands handled by [`format_special_rust_args`].
fn format_standard_rust_args(
    command: &RecordedCommand,
    discard: &mut &'static str,
) -> Option<String> {
    use RecordedCommand as C;
    Some(match command {
        C::SwitchToDefaultContent
        | C::SwitchToParentFrame
        | C::WaitForReadyStateComplete
        | C::MaximizeWindow
        | C::SwitchToNewWindow
        | C::SwitchToNewestWindow
        | C::SwitchToDefaultWindow
        | C::GoBack
        | C::GoForward
        | C::Refresh
        | C::DeleteAllCookies
        | C::ScrollToBottom
        | C::ScrollToTop
        | C::AcceptAlert
        | C::DismissAlert
        | C::ClearLocalStorage
        | C::CloseWindow
        | C::OpenNewWindow
        | C::SetContentToDefault
        | C::SetContentToParent
        | C::SaveScreenshotToLogs
        | C::SavePageSourceToLogs
        | C::ShowFileChoosers
        | C::ProcessDeferredAsserts
        | C::ActivateDemoMode
        | C::DeactivateDemoMode
        | C::ClearSessionStorage => String::new(),
        C::WaitForAndAcceptAlert | C::WaitForAndDismissAlert => {
            "std::time::Duration::from_secs(10)".to_owned()
        }
        C::FindElement { .. } | C::FindElements { .. } => {
            *discard = "let _ = ";
            one_part(command)
        }
        C::WaitForElementVisible { .. }
        | C::WaitForElementAbsent { .. }
        | C::WaitForElementNotVisible { .. }
        | C::WaitForElementPresent { .. }
        | C::WaitForElementClickable { .. } => {
            format!("{}, std::time::Duration::from_secs(10)", one_part(command))
        }
        C::Click { .. }
        | C::Clear { .. }
        | C::Submit { .. }
        | C::Hover { .. }
        | C::SelectAll { .. }
        | C::UnselectAll { .. }
        | C::CdpClick { .. }
        | C::DoubleClick { .. }
        | C::ContextClick { .. }
        | C::ScrollTo { .. }
        | C::ScrollIntoView { .. }
        | C::SmoothScrollTo { .. }
        | C::SlowScrollTo { .. }
        | C::CheckIfUnchecked { .. }
        | C::UncheckIfChecked { .. }
        | C::JsClick { .. }
        | C::JsClickIfPresent { .. }
        | C::JsClickAll { .. }
        | C::JqueryClick { .. }
        | C::JqueryClickAll { .. }
        | C::HighlightClick { .. }
        | C::ClickVisibleElements { .. }
        | C::SlowClick { .. }
        | C::HumanClick { .. }
        | C::UcClick { .. }
        | C::Highlight { .. }
        | C::WaitForElement { .. }
        | C::AssertElement { .. }
        | C::AssertElementPresent { .. }
        | C::AssertElementNotVisible { .. }
        | C::AssertNonEmptyText { .. }
        | C::DeferredAssertElement { .. }
        | C::DeferredAssertElementPresent { .. }
        | C::DeferredAssertNonEmptyText { .. }
        | C::Open { .. }
        | C::Goto { .. }
        | C::GotoIfNotUrl { .. }
        | C::AssertUrl { .. }
        | C::AssertUrlContains { .. }
        | C::ClickLinkText { .. }
        | C::ClickLink { .. }
        | C::ClickPartialLink { .. }
        | C::ClickPartialLinkText { .. }
        | C::AssertLinkText { .. }
        | C::SwitchToFrame { .. }
        | C::SetContentToFrame { .. }
        | C::AssertTitle { .. }
        | C::AssertTitleContains { .. }
        | C::SwitchToWindow { .. }
        | C::DeleteCookie { .. }
        | C::AssertDownloadedFile { .. }
        | C::SaveScreenshot { .. }
        | C::TypeAlertText { .. }
        | C::RemoveLocalStorageItem { .. }
        | C::ClickXpath { .. } => one_part(command),
        C::TypeText { .. }
        | C::SelectOptionByText { .. }
        | C::AddText { .. }
        | C::JsType { .. }
        | C::JsUpdateText { .. }
        | C::JqueryType { .. }
        | C::JqueryUpdateText { .. }
        | C::HumanType { .. }
        | C::UcType { .. }
        | C::UpdateText { .. }
        | C::SelectOptionByValue { .. }
        | C::SetValue { .. }
        | C::SendKeys { .. }
        | C::PressKeys { .. }
        | C::EnterMfaCode { .. }
        | C::RemoveAttribute { .. }
        | C::ChooseFile { .. }
        | C::DragAndDrop { .. }
        | C::HoverAndClick { .. }
        | C::SetLocalStorageItem { .. } => two_secret_parts(command),
        C::AssertText { .. }
        | C::AssertTextVisible { .. }
        | C::AssertTextNotVisible { .. }
        | C::AssertExactText { .. }
        | C::AssertExactTextNotVisible { .. }
        | C::DeferredAssertText { .. }
        | C::DeferredAssertExactText { .. } => text_first_parts(command),
        _ => return None,
    })
}

/// Formats arguments for commands with custom signatures or keyword builders.
fn format_special_rust_args<'a>(
    command: &'a RecordedCommand,
    method: &mut &'a str,
    keywords: &mut &'static str,
) -> Result<String, String> {
    use RecordedCommand as C;
    Ok(match command {
        C::OpenNewTab { url: Some(url) } => {
            *method = "open_new_tab_url";
            literal(url)
        }
        C::OpenNewTab { url: None } => String::new(),
        C::AddCookie { name, value } => format!(
            "&seleniumbase_rs::Cookie::new({}, {})",
            literal(name),
            text_argument(value)
        ),
        C::SetAttribute {
            selector,
            attribute,
            value,
        }
        | C::SetAttributes {
            selector,
            attribute,
            value,
        } => format!(
            "{}, {}, {}",
            literal(selector),
            literal(attribute.trim()),
            literal(value.trim())
        ),
        C::AssertAttribute {
            selector,
            attribute,
            content,
        } => {
            let Some(content) = content else {
                return Err(CommandError::NotNameContent {
                    action: (*method).to_owned(),
                    value: attribute.clone(),
                }
                .to_string());
            };
            format!(
                "{}, {}, {}",
                literal(selector),
                literal(attribute.trim()),
                literal(content.trim())
            )
        }
        C::SetWindowSize { width, height } => format!("{width}, {height}"),
        C::ClickWithOffset {
            selector,
            x,
            y,
            center,
        }
        | C::DoubleClickWithOffset {
            selector,
            x,
            y,
            center,
        } => {
            if *center {
                *keywords = ".center(true)";
            }
            format!("{}, {x}, {y}", literal(selector))
        }
        C::SelectOptionByIndex { selector, index } => format!("{}, {index}", literal(selector)),
        C::DragAndDropWithOffset { selector, offset } => {
            let (x, y) = parse_drag_offset(offset.as_deref()).unwrap_or((0, 0));
            format!("{}, {x}, {y}", literal(selector))
        }
        _ => {
            return Err(format!(
                "unsupported Rust codegen command: {}",
                command.name()
            ));
        }
    })
}

/// Formats a non-negative seconds value as a `std::time::Duration` constructor expression.
fn format_duration_literal(seconds: f64) -> String {
    let Ok(duration) = std::time::Duration::try_from_secs_f64(seconds) else {
        return "std::time::Duration::ZERO".to_owned();
    };
    if duration.is_zero() {
        "std::time::Duration::ZERO".to_owned()
    } else if duration.subsec_nanos() == 0 {
        format!("std::time::Duration::from_secs({})", duration.as_secs())
    } else if duration.subsec_nanos().is_multiple_of(1_000_000) {
        format!("std::time::Duration::from_millis({})", duration.as_millis())
    } else {
        format!("std::time::Duration::from_secs_f64({seconds:?})")
    }
}

pub(crate) fn rust_call(command: &RecordedCommand) -> Result<String, String> {
    use RecordedCommand as C;
    let mut method = command.name();
    if let Some(reason) = unsupported_rust_call(command, method) {
        return Err(reason);
    }
    if let C::Sleep { seconds } = command {
        let duration = format_duration_literal(*seconds);
        return Ok(format!("sb.{method}({duration}).await;"));
    }

    let mut keywords = "";
    let mut discard = "";
    let args = match format_standard_rust_args(command, &mut discard) {
        Some(args) => args,
        None => format_special_rust_args(command, &mut method, &mut keywords)?,
    };

    let note = match command {
        C::Open { url } | C::Goto { url } | C::GotoIfNotUrl { url } => {
            url_note(url).unwrap_or_default()
        }
        _ => String::new(),
    };
    Ok(format!(
        "{discard}sb.{method}({args}){keywords}.await?;{note}"
    ))
}

#[cfg(test)]
mod tests {
    use crate::api::recording::command::{CALLABLE_NAMES, RecordedCommand};
    use crate::api::recording::rust_code::{rust_call, url_note};

    fn command(name: &str, target: Option<&str>, value: Option<&str>) -> RecordedCommand {
        RecordedCommand::from_parts(name, target, value)
    }

    #[test]
    fn a_captcha_is_a_comment_that_names_the_solver() {
        let captcha = command("captcha", Some("recaptcha"), None);
        assert_eq!(
            rust_call(&captcha),
            Err("captcha (recaptcha): solve it by hand or use sb.solve_captcha()".to_owned())
        );
        let bare = command("captcha", None, None);
        assert_eq!(
            rust_call(&bare),
            Err("captcha: solve it by hand or use sb.solve_captcha()".to_owned())
        );
        let hostile = command("captcha", Some("x\n}; evil()"), None);
        let note = rust_call(&hostile).expect_err("rust call should fail");
        assert!(!note.contains('\n') && !note.contains(';'), "{note}");
        assert!(!CALLABLE_NAMES.contains(&"captcha"));
    }

    #[test]
    fn a_bot_check_page_and_changing_query_parameters_get_a_note_after_the_call() {
        let goto = |url: &str| {
            rust_call(&command("goto", Some(url), None)).expect("rust call should succeed")
        };
        assert_eq!(
            goto("https://a.test/search?q=rust"),
            "sb.goto(\"https://a.test/search?q=rust\").await?;"
        );
        let sorry = goto("https://www.google.com/sorry/index?continue=https://a.test/&q=EgR");
        assert!(
            sorry.contains(".await?; // note: a bot-check page (/sorry/)"),
            "{sorry}"
        );
        let search =
            goto("https://www.google.com/search?q=rust&sca_esv=1&ei=2&sxsrf=3&ved=4&ei=5#top");
        assert!(
            search.ends_with("(sca_esv, ei, sxsrf, ved); remove them if the page refuses a replay"),
            "{search}"
        );
        let click = rust_call(&command("click", Some("a[href*=ei]"), None))
            .expect("rust call should succeed");
        assert!(!click.contains("note"), "{click}");
        assert_eq!(url_note("https://a.test/x?sorry=/sorry/&other=1"), None);
        let both = url_note("https://a.test/sorry/x?ved=1").expect("url note should succeed");
        assert!(both.contains("/sorry/") && both.contains("ved"), "{both}");
    }

    #[test]
    fn an_action_with_no_call_says_why_and_a_typo_names_the_closest_action() {
        for (name, reason) in [
            (
                "drag_and_drop_with_offset",
                "the recording keeps the selector but not the offset",
            ),
            (
                "download_file",
                "a recorded download does not say which folder the file went to",
            ),
        ] {
            assert_eq!(
                rust_call(&command(name, Some("#a"), None)),
                Err(format!("{name}: {reason}"))
            );
        }
        assert_eq!(
            rust_call(&command("clik", Some("#a"), None)),
            Err("unknown action \"clik\"; did you mean \"click\"?".to_owned())
        );
        assert_eq!(
            rust_call(&command("levitate", Some("#a"), None)),
            Err("unknown action \"levitate\"".to_owned())
        );
    }
}
