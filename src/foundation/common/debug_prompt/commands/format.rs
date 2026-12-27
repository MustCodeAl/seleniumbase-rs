use std::io;

use super::super::render::{code_block, where_header};
use super::super::{
    COMMANDS, Failure, NO_POSITION, POST_MORTEM_COMMANDS, PromptKind, PromptPage, Scene,
};
use crate::common::color::{Style, palette, sanitize};
use crate::error::{SeleniumBaseError, remediation_badge};

/// Whether prompt output is painted with ANSI color escapes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::common::debug_prompt) enum ColorMode {
    Plain,
    Colored,
}

impl ColorMode {
    pub(super) const fn is_colored(self) -> bool {
        matches!(self, Self::Colored)
    }
}

/// How many lines of surrounding test source `l` vs `ll` renders.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ListingLength {
    Short,
    Long,
}

impl ListingLength {
    const fn is_long(self) -> bool {
        matches!(self, Self::Long)
    }
}

/// Async wrapper around [`banner`] so source loading never runs on an async worker.
pub(in crate::common::debug_prompt) async fn banner_async(
    kind: PromptKind,
    test_id: String,
    message: String,
    page: PageInfo,
    scene: Scene,
    color: ColorMode,
) -> io::Result<String> {
    tokio::task::spawn_blocking(move || banner(kind, &test_id, &message, &page, &scene, color))
        .await
        .map_err(io::Error::other)
}

/// Async wrapper around [`listing`] so source loading never runs on an async worker.
pub(super) async fn listing_async(
    kind: PromptKind,
    scene: Scene,
    length: ListingLength,
    color: ColorMode,
) -> io::Result<String> {
    tokio::task::spawn_blocking(move || listing(kind, &scene, length, color))
        .await
        .map_err(io::Error::other)
}

/// Async wrapper around [`where_text`] so source loading never runs on an async worker.
pub(super) async fn where_text_async(
    kind: PromptKind,
    test_id: String,
    page: PageInfo,
    scene: Scene,
    color: ColorMode,
) -> io::Result<String> {
    tokio::task::spawn_blocking(move || where_text(kind, &test_id, &page, &scene, color))
        .await
        .map_err(io::Error::other)
}

/// The text a pause starts with, ending at the prompt for the first command.
fn banner(
    kind: PromptKind,
    test_id: &str,
    message: &str,
    page: &PageInfo,
    scene: &Scene,
    color: ColorMode,
) -> String {
    let colored = color.is_colored();
    let mut text = String::from("\n");
    text.push_str(&label_style(kind).paint(format!("[{}]", kind.label()), colored));
    if !message.is_empty() {
        text.push_str(": ");
        text.push_str(&sanitize(message));
    }
    text.push('\n');
    text.push_str(&test_line(test_id, page, color));

    text.push_str(&code_block(kind, scene, /* long = */ false, colored));
    // Under the code and next to the prompt, where sbdb prints the failure details.
    if let Some(failure) = scene.failure() {
        text.push_str(&failure_lines(failure, color));
    }
    if kind.invites_manual_actions() {
        text.push_str("Perform your manual actions in the browser now.\n");
    }
    text.push_str(&palette::DIM.paint(commands(kind), colored));
    text.push_str("\nType 'c' and press [ENTER] to continue execution: ");
    text
}

/// The commands line of a banner or of `h`.
const fn commands(kind: PromptKind) -> &'static str {
    match kind {
        PromptKind::PostMortem => POST_MORTEM_COMMANDS,
        _ => COMMANDS,
    }
}

/// The style of the `[LABEL]` that starts a banner: bold cyan for breakpoints
/// and bold red for a post-mortem, adapting cleanly to dark and light terminal
/// backgrounds.
const fn label_style(kind: PromptKind) -> Style {
    match kind {
        PromptKind::PostMortem => palette::ERROR,
        _ => palette::BANNER_LABEL,
    }
}

/// The test and the page, as the second line of a banner.
fn test_line(test_id: &str, page: &PageInfo, color: ColorMode) -> String {
    let colored = color.is_colored();
    format!(
        "  {}  {}   {}\n",
        palette::DIM.paint("test:", colored),
        palette::STEP.paint(sanitize(test_id), colored),
        page.line(color)
    )
}

/// The lines that say what failed: the error, the step it was about with its
/// selector and address highlighted, the remediation badge, and the recovery hint.
pub(in crate::common::debug_prompt) fn failure_lines(
    failure: &Failure,
    color: ColorMode,
) -> String {
    let colored = color.is_colored();
    let mut text = format!(
        "  {} {}\n",
        palette::DIM.paint("error:", colored),
        palette::ERROR.paint(sanitize(failure.message()), colored)
    );
    if failure.selector().is_some() || failure.url().is_some() {
        text.push_str(&format!(
            "  {}  {}",
            palette::DIM.paint("step:", colored),
            palette::WARNING.paint(sanitize(failure.label()), colored)
        ));
        if let Some(selector) = failure.selector() {
            text.push_str(&format!(
                "   selector {}",
                palette::STEP.paint(sanitize(selector), colored)
            ));
        }
        if let Some(url) = failure.url() {
            text.push_str(&format!(
                "   url {}",
                palette::PATH.paint(sanitize(url), colored)
            ));
        }
        text.push('\n');
    }
    if let Some(remediation) = failure.remediation() {
        let (badge, style) = remediation_badge(remediation);
        text.push_str(&format!(
            "  {}  {}\n",
            palette::DIM.paint("next:", colored),
            style.paint(badge, colored)
        ));
    }
    if let Some(hint) = failure.hint() {
        text.push_str(&format!(
            "  {}  {}\n",
            palette::WARNING.paint("hint:", colored),
            sanitize(hint)
        ));
    }
    text
}

/// The answer to `l` and `ll`: the code of the scene, or why there is none.
fn listing(kind: PromptKind, scene: &Scene, length: ListingLength, color: ColorMode) -> String {
    let block = code_block(kind, scene, length.is_long(), color.is_colored());
    if block.is_empty() {
        format!("{NO_POSITION}\n")
    } else {
        block
    }
}

/// The answer to `w`: where the pause is, and the test and page.
fn where_text(
    kind: PromptKind,
    test_id: &str,
    page: &PageInfo,
    scene: &Scene,
    color: ColorMode,
) -> String {
    let mut text = match scene.spot() {
        Some(spot) => where_header(kind, spot, color.is_colored()),
        None => format!("{NO_POSITION}\n"),
    };
    text.push_str(&test_line(test_id, page, color));
    text
}

/// The answer to `dt`.
pub(super) async fn devtools_report(page: &dyn PromptPage, color: ColorMode) -> String {
    match page.devtools_url().await {
        Ok(Some(url)) => format!(
            "DevTools: {}\nOpen it in a Chrome window; the prompt does not open one.\n",
            palette::PATH.paint(sanitize(&url), color.is_colored())
        ),
        Ok(None) => "DevTools is not reachable from this browser: the pure CDP engine (sb_cdp) has an endpoint to point at, and `sbrs devtools` starts a browser that has one.\n".to_owned(),
        Err(error) => format!("could not look for DevTools: {}\n", sanitize(&error.to_string())),
    }
}

/// The answer to `h`.
pub(super) fn help(kind: PromptKind, color: ColorMode) -> String {
    let mut text = format!(
        "{}\n",
        palette::DIM.paint(commands(kind), color.is_colored())
    );
    text.push_str("  c, continue   go on with the test\n");
    if kind == PromptKind::PostMortem {
        text.push_str("  r, retry      run the test again with a new browser\n");
    }
    text.push_str(
        "  s, screenshot save the viewport as breakpoint_<n>.png\n  src, source   save the page's HTML as page_source_<n>.html\n  u, url        show the page's address and title\n  js <expr>     evaluate a JavaScript expression and show its value\n  pp <expr>     the same as js\n  p <expr>      the same, on one line\n  find <css>    inspect up to 10 matching elements as a table (f)\n  text [css]    the visible text of an element or the page (t)\n  html [css]    the HTML of an element or the page\n  cookies, ck   list document.cookie entries visible to JavaScript\n  storage, ls   list localStorage and sessionStorage entries\n  l, list       list the code around the pause again\n  ll, longlist  list more of it\n  w, where      show where in the test the pause is\n  dt, devtools  show the address of Chrome's DevTools for this tab\n  tui           open the interactive terminal debugger UI (when built with feature tui)\n  q, quit       stop the test\n",
    );
    text
}

/// What the page answered when the prompt asked for its address and title.
pub(in crate::common::debug_prompt) struct PageInfo {
    /// The address, or why the page cannot be asked.
    pub(super) url: Result<String, SeleniumBaseError>,
    /// The title, when it could be read.
    pub(super) title: Option<String>,
}

impl PageInfo {
    pub(in crate::common::debug_prompt) async fn read(page: &dyn PromptPage) -> Self {
        let url = page.url().await;
        let title = match page.title().await {
            Ok(title) => Some(title),
            Err(error) => {
                tracing::debug!(%error, "debug prompt could not read page title");
                None
            }
        };
        Self { url, title }
    }

    /// `page: <url>  "<title>"`, or why the page cannot be asked.
    pub(super) fn line(&self, color: ColorMode) -> String {
        let colored = color.is_colored();
        match (&self.url, &self.title) {
            (Ok(url), Some(title)) => format!(
                "page: {}  {}",
                palette::PATH.paint(sanitize(url), colored),
                palette::DIM.paint(format!("\"{}\"", sanitize(title)), colored)
            ),
            (Ok(url), None) => format!("page: {}", palette::PATH.paint(sanitize(url), colored)),
            (Err(error), _) => format!("page: (unavailable: {})", sanitize(&error.to_string())),
        }
    }
}
