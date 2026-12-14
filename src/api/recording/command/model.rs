use std::fmt;

/// What one recorded action does.
///
/// The variants are named after the `BaseCase` method they
/// call; the snake case name of the method is the name of the action in a saved
/// recording ([`name`](Self::name)).
///
/// A name this crate does not know is [`Unknown`](Self::Unknown), and a known
/// name whose arguments are missing or cannot be read is
/// [`Malformed`](Self::Malformed). Both are kept as they were recorded, so a
/// saved recording loses nothing, and the generators say why they write no
/// call for them.
///
/// # Examples
///
/// ```
/// use seleniumbase_rs::api::recorder::{ActionRecorder, RecordedCommand};
///
/// let mut recorder = ActionRecorder::default();
/// recorder.record(RecordedCommand::Open {
///     url: "https://example.com".to_owned(),
/// });
/// recorder.record(RecordedCommand::Click {
///     selector: "#go".to_owned(),
/// });
/// assert!(recorder.to_rust_script().contains("sb.click(\"#go\").await?;"));
///
/// // The name, target and value of a saved recording make the same command.
/// let click = RecordedCommand::from_parts("click", Some("#go"), None);
/// assert_eq!(click.name(), "click");
/// assert_eq!(click.to_string(), "click #go");
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum RecordedCommand {
    /// Opens `url` (`open`; the old name `navigate` is the same action).
    Open { url: String },
    /// Opens `url` (`goto`), the call Python's recorder writes.
    Goto { url: String },
    /// Opens `url` unless the browser is on it already (`goto_if_not_url`).
    GotoIfNotUrl { url: String },
    /// Clicks the element `selector` (`click`).
    Click { selector: String },
    /// Types `text` into the element `selector`, after it is cleared
    /// (`type_text`; the old name `type` is the same action).
    TypeText { selector: String, text: String },
    /// Clears the element `selector` (`clear`).
    Clear { selector: String },
    /// Follows an anchor matching exact visible text `link_text` (`click_link_text`).
    ClickLinkText { link_text: String },
    /// Follows an anchor via the `click_link` shorthand matching exact text `link_text`.
    ClickLink { link_text: String },
    /// Clicks the link whose text holds `link_text` (`click_partial_link`).
    ClickPartialLink { link_text: String },
    /// Clicks the link whose text holds `link_text` (`click_partial_link_text`).
    ClickPartialLinkText { link_text: String },
    /// Submits the form of the element `selector` (`submit`).
    Submit { selector: String },
    /// Moves the mouse over the element `selector` (`hover`).
    Hover { selector: String },
    /// Selects the option with the text `text` in the list `selector`
    /// (`select_option_by_text`).
    SelectOptionByText { selector: String, text: String },
    /// Selects the option with the value `value` in the list `selector`
    /// (`select_option_by_value`).
    SelectOptionByValue { selector: String, value: String },
    /// Selects the option number `index` in the list `selector`, counting from
    /// zero (`select_option_by_index`).
    SelectOptionByIndex { selector: String, index: usize },
    /// Selects every option of the list `selector` (`select_all`).
    SelectAll { selector: String },
    /// Clears the selection of the list `selector` (`unselect_all`).
    UnselectAll { selector: String },
    /// Switches into the frame `frame` (`switch_to_frame`), a selector or a
    /// name.
    SwitchToFrame { frame: String },
    /// Switches back to the top document (`switch_to_default_content`).
    SwitchToDefaultContent,
    /// Switches to the parent of the current frame (`switch_to_parent_frame`).
    SwitchToParentFrame,
    /// Drags the element `source` onto the element `destination`
    /// (`drag_and_drop`).
    DragAndDrop { source: String, destination: String },
    /// Clicks the element `selector` with a script call of the pure CDP
    /// engine (`cdp_click`; the old name `cdp_click_element` is the same
    /// action).
    CdpClick { selector: String },
    /// Waits ten seconds for the element `selector` to be visible
    /// (`wait_for_element_visible`).
    WaitForElementVisible { selector: String },
    /// Waits ten seconds for the element `selector` to leave the page
    /// (`wait_for_element_absent`).
    WaitForElementAbsent { selector: String },
    /// Waits ten seconds for the element `selector` to be hidden
    /// (`wait_for_element_not_visible`).
    WaitForElementNotVisible { selector: String },
    /// Waits ten seconds for the element `selector` to be in the page
    /// (`wait_for_element_present`).
    WaitForElementPresent { selector: String },
    /// Waits ten seconds for the element `selector` to be clickable
    /// (`wait_for_element_clickable`).
    WaitForElementClickable { selector: String },
    /// Waits for the page to finish loading (`wait_for_ready_state_complete`).
    WaitForReadyStateComplete,
    /// Asserts that the element `selector` shows the text `text`
    /// (`assert_text`).
    AssertText { text: String, selector: String },
    /// Asserts that the element `selector` shows the text `text`
    /// (`assert_text_visible`).
    AssertTextVisible { text: String, selector: String },
    /// Asserts that the element `selector` does not show the text `text`
    /// (`assert_text_not_visible`).
    AssertTextNotVisible { text: String, selector: String },
    /// Asserts that the element `selector` shows exactly the text `text`
    /// (`assert_exact_text`).
    AssertExactText { text: String, selector: String },
    /// Asserts that the attribute `attribute` of the element `selector` is
    /// `content` (`assert_attribute`). Without `content` the attribute need
    /// only exist, which the Gherkin step says; the Rust generators need it.
    AssertAttribute {
        selector: String,
        attribute: String,
        content: Option<String>,
    },
    /// Asserts that the title of the page is `title` (`assert_title`).
    AssertTitle { title: String },
    /// Asserts that the title of the page holds `title`
    /// (`assert_title_contains`).
    AssertTitleContains { title: String },
    /// Asserts that a link has the text `link_text` (`assert_link_text`).
    AssertLinkText { link_text: String },
    /// Expands the active browser window to fill the screen (`maximize_window`).
    MaximizeWindow,
    /// Sets the size of the window in pixels (`set_window_size`).
    SetWindowSize { width: u32, height: u32 },
    /// Switches to the window `window`, a handle or a number
    /// (`switch_to_window`).
    SwitchToWindow { window: String },
    /// Switches to the window that opened last (`switch_to_new_window`).
    SwitchToNewWindow,
    /// Moves focus to the last window in WebDriver handle order (`switch_to_newest_window`).
    SwitchToNewestWindow,
    /// Switches to the first window (`switch_to_default_window`).
    SwitchToDefaultWindow,
    /// Goes back one page (`go_back`).
    GoBack,
    /// Goes forward one page (`go_forward`).
    GoForward,
    /// Reloads the page (`refresh`).
    Refresh,
    /// Deletes every cookie (`delete_all_cookies`).
    DeleteAllCookies,
    /// Removes the named browser cookie from the active domain (`delete_cookie`).
    DeleteCookie { name: String },
    /// Adds the cookie `name` with the value `value` (`add_cookie`). A password
    /// typed in the browser is `SECRET_PLACEHOLDER`.
    AddCookie { name: String, value: String },
    /// Double-clicks the element `selector` (`double_click`).
    DoubleClick { selector: String },
    /// Right-clicks the element `selector` (`context_click`).
    ContextClick { selector: String },
    /// Clicks `x`, `y` pixels from the top-left corner of the element
    /// `selector`, or from its centre when `center` (`click_with_offset`).
    ClickWithOffset {
        selector: String,
        x: i64,
        y: i64,
        center: bool,
    },
    /// Double-clicks `x`, `y` pixels from the top-left corner of the element
    /// `selector`, or from its centre when `center`
    /// (`double_click_with_offset`).
    DoubleClickWithOffset {
        selector: String,
        x: i64,
        y: i64,
        center: bool,
    },
    /// Scrolls to the element `selector` (`scroll_to`).
    ScrollTo { selector: String },
    /// Scrolls to the bottom of the page (`scroll_to_bottom`).
    ScrollToBottom,
    /// Scrolls to the top of the page (`scroll_to_top`).
    ScrollToTop,
    /// Scrolls the element `selector` into view (`scroll_into_view`).
    ScrollIntoView { selector: String },
    /// Scrolls to the element `selector` smoothly (`smooth_scroll_to`).
    SmoothScrollTo { selector: String },
    /// Scrolls to the element `selector` slowly (`slow_scroll_to`).
    SlowScrollTo { selector: String },
    /// Checks the box `selector` if it is not checked (`check_if_unchecked`).
    CheckIfUnchecked { selector: String },
    /// Unchecks the box `selector` if it is checked (`uncheck_if_checked`).
    UncheckIfChecked { selector: String },
    /// Types `text` after what the element `selector` holds (`add_text`).
    AddText { selector: String, text: String },
    /// Sends the keys `keys` to the element `selector` (`send_keys`).
    SendKeys { selector: String, keys: String },
    /// Clicks the element `selector` with a script (`js_click`).
    JsClick { selector: String },
    /// Types `text` into the element `selector` with a script (`js_type`).
    JsType { selector: String, text: String },
    /// Sets the text of the element `selector` with a script
    /// (`js_update_text`).
    JsUpdateText { selector: String, text: String },
    /// Clicks the element `selector` with a script when it is in the page
    /// (`js_click_if_present`).
    JsClickIfPresent { selector: String },
    /// Clicks every element `selector` with a script (`js_click_all`).
    JsClickAll { selector: String },
    /// Clicks the element `selector` with jQuery (`jquery_click`).
    JqueryClick { selector: String },
    /// Clicks every element `selector` with jQuery (`jquery_click_all`).
    JqueryClickAll { selector: String },
    /// Types `text` into the element `selector` with jQuery (`jquery_type`).
    JqueryType { selector: String, text: String },
    /// Sets the text of the element `selector` with jQuery
    /// (`jquery_update_text`).
    JqueryUpdateText { selector: String, text: String },
    /// Sets the attribute `attribute` of the element `selector` to `value`
    /// (`set_attribute`).
    SetAttribute {
        selector: String,
        attribute: String,
        value: String,
    },
    /// Removes the attribute `attribute` of the element `selector`
    /// (`remove_attribute`).
    RemoveAttribute { selector: String, attribute: String },
    /// Chooses the file `path` in the file input `selector` (`choose_file`).
    ChooseFile { selector: String, path: String },
    /// Waits ten seconds for an alert and accepts it
    /// (`wait_for_and_accept_alert`).
    WaitForAndAcceptAlert,
    /// Waits ten seconds for an alert and dismisses it
    /// (`wait_for_and_dismiss_alert`).
    WaitForAndDismissAlert,
    /// Confirms the open JavaScript alert/confirm dialog (`accept_alert`).
    AcceptAlert,
    /// Dismisses the alert (`dismiss_alert`).
    DismissAlert,
    /// Types `text` into the alert (`type_alert_text`).
    TypeAlertText { text: String },
    /// Empties all entries from the current origin's `localStorage` (`clear_local_storage`).
    ClearLocalStorage,
    /// Deletes a single entry by `key` from `localStorage` (`remove_local_storage_item`).
    RemoveLocalStorageItem { key: String },
    /// Writes or overwrites a string entry under `key` in `localStorage` (`set_local_storage_item`).
    SetLocalStorageItem { key: String, value: String },
    /// Terminates the active browser tab or window (`close_window`).
    CloseWindow,
    /// Clicks the element `selector` after it is highlighted
    /// (`highlight_click`).
    HighlightClick { selector: String },
    /// Spawns and activates an additional top-level browser window (`open_new_window`).
    OpenNewWindow,
    /// Invokes click on every currently displayed match for `selector` (`click_visible_elements`).
    ClickVisibleElements { selector: String },
    /// Finds the element `selector` (`find_element`); the element is not
    /// used.
    FindElement { selector: String },
    /// Finds the elements `selector` (`find_elements`); they are not used.
    FindElements { selector: String },
    /// Clicks the element `selector` slowly (`slow_click`).
    SlowClick { selector: String },
    /// Types `text` into the element `selector` like a person (`human_type`).
    HumanType { selector: String, text: String },
    /// Clicks the element `selector` like a person (`human_click`).
    HumanClick { selector: String },
    /// Clicks the element `selector` without the signs of a driver
    /// (`uc_click`).
    UcClick { selector: String },
    /// Types `text` into the element `selector` without the signs of a driver
    /// (`uc_type`).
    UcType { selector: String, text: String },
    /// Sets the text of the element `selector` to `text` (`update_text`).
    UpdateText { selector: String, text: String },
    /// Pauses for `seconds` (`sleep`).
    Sleep { seconds: f64 },
    /// Clicks the element `xpath` (`click_xpath`).
    ClickXpath { xpath: String },
    /// Highlights the element `selector` (`highlight`).
    Highlight { selector: String },
    /// Presses the keys `keys` in the element `selector` (`press_keys`).
    PressKeys { selector: String, keys: String },
    /// Types the one-time code `code` into the element `selector`
    /// (`enter_mfa_code`).
    EnterMfaCode { selector: String, code: String },
    /// Moves to the element `hover_selector`, then clicks the element
    /// `click_selector` (`hover_and_click`).
    HoverAndClick {
        hover_selector: String,
        click_selector: String,
    },
    /// Sets the value of the element `selector` to `value` (`set_value`).
    SetValue { selector: String, value: String },
    /// Makes the frame `frame` the content that the next calls act on
    /// (`set_content_to_frame`).
    SetContentToFrame { frame: String },
    /// Makes the top document the content that the next calls act on
    /// (`set_content_to_default`).
    SetContentToDefault,
    /// Makes the parent of the current content the content that the next
    /// calls act on (`set_content_to_parent`).
    SetContentToParent,
    /// Polls until an element matching `selector` becomes visible (`wait_for_element`).
    WaitForElement { selector: String },
    /// Asserts that the element `selector` is visible (`assert_element`).
    AssertElement { selector: String },
    /// Asserts that the element `selector` is in the page
    /// (`assert_element_present`).
    AssertElementPresent { selector: String },
    /// Asserts that the element `selector` is hidden
    /// (`assert_element_not_visible`).
    AssertElementNotVisible { selector: String },
    /// Asserts that the element `selector` holds text (`assert_non_empty_text`).
    AssertNonEmptyText { selector: String },
    /// Checks that the element `selector` is visible when the test ends
    /// (`deferred_assert_element`).
    DeferredAssertElement { selector: String },
    /// Checks that the element `selector` is in the page when the test ends
    /// (`deferred_assert_element_present`).
    DeferredAssertElementPresent { selector: String },
    /// Checks that the element `selector` holds text when the test ends
    /// (`deferred_assert_non_empty_text`).
    DeferredAssertNonEmptyText { selector: String },
    /// Checks that the element `selector` shows `text` when the test ends
    /// (`deferred_assert_text`).
    DeferredAssertText { text: String, selector: String },
    /// Checks that the element `selector` shows exactly `text` when the test
    /// ends (`deferred_assert_exact_text`).
    DeferredAssertExactText { text: String, selector: String },
    /// Asserts that the element `selector` does not show exactly `text`
    /// (`assert_exact_text_not_visible`).
    AssertExactTextNotVisible { text: String, selector: String },
    /// Sets the attribute `attribute` of every element `selector` to `value`
    /// (`set_attributes`).
    SetAttributes {
        selector: String,
        attribute: String,
        value: String,
    },
    /// Asserts that the address of the page is `url` (`assert_url`).
    AssertUrl { url: String },
    /// Asserts that the address of the page holds `url` (`assert_url_contains`).
    AssertUrlContains { url: String },
    /// Verifies that file `name` exists inside the test download folder (`assert_downloaded_file`).
    AssertDownloadedFile { name: String },
    /// Saves a screenshot as the file `name` (`save_screenshot`).
    SaveScreenshot {
        name: String,
        folder: Option<String>,
    },
    /// Captures the viewport image into the active test log directory (`save_screenshot_to_logs`).
    SaveScreenshotToLogs,
    /// Dumps current DOM HTML into the active test log directory (`save_page_source_to_logs`).
    SavePageSourceToLogs,
    /// Shows the file choosers of the page (`show_file_choosers`).
    ShowFileChoosers,
    /// Checks the deferred assertions (`process_deferred_asserts`).
    ProcessDeferredAsserts,
    /// Turns demo mode on (`activate_demo_mode`).
    ActivateDemoMode,
    /// Turns demo mode off (`deactivate_demo_mode`).
    DeactivateDemoMode,
    /// Empties all entries from the current origin's `sessionStorage` (`clear_session_storage`).
    ClearSessionStorage,
    /// Opens a new tab, at `url` when the recording remembers the page it
    /// opened (`open_new_tab`).
    OpenNewTab { url: Option<String> },

    /// A CAPTCHA widget that a person worked in a frame (`captcha`); the
    /// provider is what the page script saw. It has no call: the generators
    /// write a comment that says to solve the widget by hand or with
    /// `solve_captcha`.
    Captcha { provider: Option<String> },
    /// A drag with an offset (`drag_and_drop_with_offset`). `BaseCase` records
    /// the selector but not the offset, so there is no call to write.
    DragAndDropWithOffset {
        selector: String,
        offset: Option<String>,
    },
    /// A download (`download_file`) of `url`, into `destination` if the
    /// recording knows it. It does not say which folder the file went to, so
    /// there is no call to write.
    DownloadFile {
        url: String,
        destination: Option<String>,
    },
    /// A page saved as a PDF in the logs (`save_as_pdf_to_logs`); the
    /// recording does not hold the file name the call needs.
    SaveAsPdfToLogs,
    /// A screenshot saved as `name` in `folder` (`save_screenshot_to_folder`);
    /// `BaseCase::save_screenshot` takes a file name only.
    SaveScreenshotToFolder {
        name: String,
        folder: Option<String>,
    },

    /// An action whose name this crate does not know, as it was recorded.
    Unknown {
        name: String,
        target: Option<String>,
        value: Option<String>,
    },
    /// An action whose name is known but whose arguments are missing or cannot
    /// be read, as it was recorded, with what is wrong.
    Malformed {
        name: String,
        target: Option<String>,
        value: Option<String>,
        error: CommandError,
    },
}

/// What is wrong with the arguments of a recorded action
/// ([`RecordedCommand::Malformed`]).
///
/// The text of each case is what the generators write after `// skipped:` and
/// what a replay reports. `action` is the name of the action as the generators
/// know it (`type_text` for a recorded `type`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommandError {
    /// The action needs a target and has none.
    MissingTarget { action: String },
    /// The action needs a value and has none.
    MissingValue { action: String },
    /// Input string lacks the expected `name=content` cookie syntax.
    NotNameContent { action: String, value: String },
    /// Target string could not be parsed as comma-separated viewport dimensions.
    NotWidthHeight { action: String, target: String },
    /// The value is not `x, y` or `x, y, center`.
    NotOffset { action: String, value: String },
    /// `what` (a width, an index, an offset) is not a whole number in range.
    NotWholeNumber {
        action: String,
        what: &'static str,
        text: String,
    },
    /// The text is not a number of seconds.
    NotSeconds { action: String, text: String },
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingTarget { action } => write!(f, "{action} has no target"),
            Self::MissingValue { action } => write!(f, "{action} has no value"),
            Self::NotNameContent { action, value } => {
                write!(f, "{action}: value {value:?} is not name=content")
            }
            Self::NotWidthHeight { action, target } => {
                write!(f, "{action}: target {target:?} is not width,height")
            }
            Self::NotOffset { action, value } => {
                write!(f, "{action}: value {value:?} is not x, y")
            }
            Self::NotWholeNumber { action, what, text } => {
                write!(
                    f,
                    "{action}: {what} {text:?} is not a whole number in range"
                )
            }
            Self::NotSeconds { action, text } => {
                write!(f, "{action}: {text:?} is not a number of seconds")
            }
        }
    }
}

impl std::error::Error for CommandError {}

impl fmt::Display for RecordedCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())?;
        let (target, value) = self.parts();
        if let Some(target) = target {
            write!(f, " {target}")?;
        }
        if let Some(value) = value {
            write!(f, " {value:?}")?;
        }
        Ok(())
    }
}
