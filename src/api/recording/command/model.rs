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
    Open {
        /// Destination HTTP, HTTPS, or file URL to load.
        url: String,
    },
    /// Opens `url` (`goto`), the call Python's recorder writes.
    Goto {
        /// Destination page URL passed to `goto`.
        url: String,
    },
    /// Opens `url` unless the browser is on it already (`goto_if_not_url`).
    GotoIfNotUrl {
        /// Expected URL to compare against the active page before navigating.
        url: String,
    },
    /// Clicks the element `selector` (`click`).
    Click {
        /// CSS or XPath locator of the clickable element.
        selector: String,
    },
    /// Types `text` into the element `selector`, after it is cleared
    /// (`type_text`; the old name `type` is the same action).
    TypeText {
        /// CSS or XPath locator of the input element to clear and fill.
        selector: String,
        /// Characters written into the field after clearing it.
        text: String,
    },
    /// Clears the element `selector` (`clear`).
    Clear {
        /// CSS or XPath locator of the editable element to empty.
        selector: String,
    },
    /// Follows an anchor matching exact visible text `link_text` (`click_link_text`).
    ClickLinkText {
        /// Exact visible text of the target anchor element.
        link_text: String,
    },
    /// Follows an anchor via the `click_link` shorthand matching exact text `link_text`.
    ClickLink {
        /// Exact visible text of the target link.
        link_text: String,
    },
    /// Clicks the link whose text holds `link_text` (`click_partial_link`).
    ClickPartialLink {
        /// Substring matched against anchor visible text.
        link_text: String,
    },
    /// Clicks the link whose text holds `link_text` (`click_partial_link_text`).
    ClickPartialLinkText {
        /// Substring matched against anchor visible text.
        link_text: String,
    },
    /// Submits the form of the element `selector` (`submit`).
    Submit {
        /// CSS or XPath locator of the form or a control inside it.
        selector: String,
    },
    /// Moves the mouse over the element `selector` (`hover`).
    Hover {
        /// CSS or XPath locator of the element to point at.
        selector: String,
    },
    /// Selects the option with the text `text` in the list `selector`
    /// (`select_option_by_text`).
    SelectOptionByText {
        /// CSS or XPath locator of the `<select>` dropdown element.
        selector: String,
        /// Visible label text of the `<option>` to choose.
        text: String,
    },
    /// Selects the option with the value `value` in the list `selector`
    /// (`select_option_by_value`).
    SelectOptionByValue {
        /// CSS or XPath locator of the `<select>` dropdown element.
        selector: String,
        /// HTML `value` attribute of the `<option>` to choose.
        value: String,
    },
    /// Selects the option number `index` in the list `selector`, counting from
    /// zero (`select_option_by_index`).
    SelectOptionByIndex {
        /// CSS or XPath locator of the `<select>` dropdown element.
        selector: String,
        /// Zero-based position of the `<option>` inside the dropdown.
        index: usize,
    },
    /// Selects every option of the list `selector` (`select_all`).
    SelectAll {
        /// CSS or XPath locator of the multi-select `<select>` element.
        selector: String,
    },
    /// Clears the selection of the list `selector` (`unselect_all`).
    UnselectAll {
        /// CSS or XPath locator of the multi-select `<select>` element.
        selector: String,
    },
    /// Switches into the frame `frame` (`switch_to_frame`), a selector or a
    /// name.
    SwitchToFrame {
        /// Frame CSS/XPath selector, `name` attribute, or numeric index string.
        frame: String,
    },
    /// Switches back to the top document (`switch_to_default_content`).
    SwitchToDefaultContent,
    /// Switches to the parent of the current frame (`switch_to_parent_frame`).
    SwitchToParentFrame,
    /// Drags the element `source` onto the element `destination`
    /// (`drag_and_drop`).
    DragAndDrop {
        /// Locator of the draggable element picked up at drag start.
        source: String,
        /// Locator of the drop target element where the pointer releases.
        destination: String,
    },
    /// Clicks the element `selector` with a script call of the pure CDP
    /// engine (`cdp_click`; the old name `cdp_click_element` is the same
    /// action).
    CdpClick {
        /// CSS or XPath locator clicked through CDP input dispatch.
        selector: String,
    },
    /// Waits ten seconds for the element `selector` to be visible
    /// (`wait_for_element_visible`).
    WaitForElementVisible {
        /// CSS or XPath locator awaited until displayed.
        selector: String,
    },
    /// Waits ten seconds for the element `selector` to leave the page
    /// (`wait_for_element_absent`).
    WaitForElementAbsent {
        /// CSS or XPath locator awaited until removed from the DOM.
        selector: String,
    },
    /// Waits ten seconds for the element `selector` to be hidden
    /// (`wait_for_element_not_visible`).
    WaitForElementNotVisible {
        /// CSS or XPath locator awaited until hidden or detached.
        selector: String,
    },
    /// Waits ten seconds for the element `selector` to be in the page
    /// (`wait_for_element_present`).
    WaitForElementPresent {
        /// CSS or XPath locator awaited until attached to the DOM.
        selector: String,
    },
    /// Waits ten seconds for the element `selector` to be clickable
    /// (`wait_for_element_clickable`).
    WaitForElementClickable {
        /// CSS or XPath locator awaited until visible and enabled.
        selector: String,
    },
    /// Waits for the page to finish loading (`wait_for_ready_state_complete`).
    WaitForReadyStateComplete,
    /// Asserts that the element `selector` shows the text `text`
    /// (`assert_text`).
    AssertText {
        /// Substring expected inside the element's visible text.
        text: String,
        /// CSS or XPath locator of the checked element.
        selector: String,
    },
    /// Asserts that the element `selector` shows the text `text`
    /// (`assert_text_visible`).
    AssertTextVisible {
        /// Substring expected to be visibly rendered by the element.
        text: String,
        /// CSS or XPath locator of the checked element.
        selector: String,
    },
    /// Asserts that the element `selector` does not show the text `text`
    /// (`assert_text_not_visible`).
    AssertTextNotVisible {
        /// Substring that must not appear visibly in the element.
        text: String,
        /// CSS or XPath locator of the checked element.
        selector: String,
    },
    /// Asserts that the element `selector` shows exactly the text `text`
    /// (`assert_exact_text`).
    AssertExactText {
        /// Full trimmed visible text the element must match exactly.
        text: String,
        /// CSS or XPath locator of the checked element.
        selector: String,
    },
    /// Asserts that the attribute `attribute` of the element `selector` is
    /// `content` (`assert_attribute`). Without `content` the attribute need
    /// only exist, which the Gherkin step says; the Rust generators need it.
    AssertAttribute {
        /// CSS or XPath locator of the inspected element.
        selector: String,
        /// HTML attribute name checked on the matched element.
        attribute: String,
        /// Expected attribute value, or `None` to verify presence only.
        content: Option<String>,
    },
    /// Asserts that the title of the page is `title` (`assert_title`).
    AssertTitle {
        /// Exact `document.title` string expected on the active page.
        title: String,
    },
    /// Asserts that the title of the page holds `title`
    /// (`assert_title_contains`).
    AssertTitleContains {
        /// Substring expected within `document.title`.
        title: String,
    },
    /// Asserts that a link has the text `link_text` (`assert_link_text`).
    AssertLinkText {
        /// Exact visible anchor text expected on the page.
        link_text: String,
    },
    /// Expands the active browser window to fill the screen (`maximize_window`).
    MaximizeWindow,
    /// Sets the size of the window in pixels (`set_window_size`).
    SetWindowSize {
        /// Target outer window width in CSS pixels.
        width: u32,
        /// Target outer window height in CSS pixels.
        height: u32,
    },
    /// Switches to the window `window`, a handle or a number
    /// (`switch_to_window`).
    SwitchToWindow {
        /// Zero-based window index string or WebDriver window handle identifier.
        window: String,
    },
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
    DeleteCookie {
        /// Cookie key removed from the active document's cookie jar.
        name: String,
    },
    /// Adds the cookie `name` with the value `value` (`add_cookie`). A password
    /// typed in the browser is `SECRET_PLACEHOLDER`.
    AddCookie {
        /// Cookie name added to the active origin.
        name: String,
        /// Cookie string payload (redacted to `SECRET_PLACEHOLDER` for secrets).
        value: String,
    },
    /// Double-clicks the element `selector` (`double_click`).
    DoubleClick {
        /// CSS or XPath locator of the double-clicked element.
        selector: String,
    },
    /// Right-clicks the element `selector` (`context_click`).
    ContextClick {
        /// CSS or XPath locator of the context-clicked element.
        selector: String,
    },
    /// Clicks `x`, `y` pixels from the top-left corner of the element
    /// `selector`, or from its centre when `center` (`click_with_offset`).
    ClickWithOffset {
        /// CSS or XPath locator of the reference element.
        selector: String,
        /// Horizontal click offset in pixels.
        x: i64,
        /// Vertical click offset in pixels.
        y: i64,
        /// When `true`, `(x, y)` is measured from the element's center instead of top-left.
        center: bool,
    },
    /// Double-clicks `x`, `y` pixels from the top-left corner of the element
    /// `selector`, or from its centre when `center`
    /// (`double_click_with_offset`).
    DoubleClickWithOffset {
        /// CSS or XPath locator of the reference element.
        selector: String,
        /// Horizontal double-click offset in pixels.
        x: i64,
        /// Vertical double-click offset in pixels.
        y: i64,
        /// When `true`, `(x, y)` is measured from the element's center instead of top-left.
        center: bool,
    },
    /// Scrolls to the element `selector` (`scroll_to`).
    ScrollTo {
        /// CSS or XPath locator scrolled into the viewport.
        selector: String,
    },
    /// Scrolls to the bottom of the page (`scroll_to_bottom`).
    ScrollToBottom,
    /// Scrolls to the top of the page (`scroll_to_top`).
    ScrollToTop,
    /// Scrolls the element `selector` into view (`scroll_into_view`).
    ScrollIntoView {
        /// CSS or XPath locator brought into view via DOM scrolling.
        selector: String,
    },
    /// Scrolls to the element `selector` smoothly (`smooth_scroll_to`).
    SmoothScrollTo {
        /// CSS or XPath locator scrolled to with smooth animation.
        selector: String,
    },
    /// Scrolls to the element `selector` slowly (`slow_scroll_to`).
    SlowScrollTo {
        /// CSS or XPath locator scrolled to in incremental steps.
        selector: String,
    },
    /// Checks the box `selector` if it is not checked (`check_if_unchecked`).
    CheckIfUnchecked {
        /// CSS or XPath locator of the checkbox input.
        selector: String,
    },
    /// Unchecks the box `selector` if it is checked (`uncheck_if_checked`).
    UncheckIfChecked {
        /// CSS or XPath locator of the checkbox input.
        selector: String,
    },
    /// Types `text` after what the element `selector` holds (`add_text`).
    AddText {
        /// CSS or XPath locator of the input element appended to.
        selector: String,
        /// Characters appended without clearing existing input content.
        text: String,
    },
    /// Sends the keys `keys` to the element `selector` (`send_keys`).
    SendKeys {
        /// CSS or XPath locator of the element receiving keystrokes.
        selector: String,
        /// Key sequence or text payload dispatched to the element.
        keys: String,
    },
    /// Clicks the element `selector` with a script (`js_click`).
    JsClick {
        /// CSS or XPath locator triggered via `element.click()`.
        selector: String,
    },
    /// Types `text` into the element `selector` with a script (`js_type`).
    JsType {
        /// CSS or XPath locator of the input modified through JavaScript.
        selector: String,
        /// Text written into the element's value via script.
        text: String,
    },
    /// Sets the text of the element `selector` with a script
    /// (`js_update_text`).
    JsUpdateText {
        /// CSS or XPath locator of the input replaced through JavaScript.
        selector: String,
        /// Replacement string assigned to the element via script.
        text: String,
    },
    /// Clicks the element `selector` with a script when it is in the page
    /// (`js_click_if_present`).
    JsClickIfPresent {
        /// CSS or XPath locator clicked through JavaScript only if matched.
        selector: String,
    },
    /// Clicks every element `selector` with a script (`js_click_all`).
    JsClickAll {
        /// CSS or XPath locator whose matching nodes are all script-clicked.
        selector: String,
    },
    /// Clicks the element `selector` with jQuery (`jquery_click`).
    JqueryClick {
        /// CSS or jQuery selector clicked via jQuery.
        selector: String,
    },
    /// Clicks every element `selector` with jQuery (`jquery_click_all`).
    JqueryClickAll {
        /// CSS or jQuery selector whose matching elements are all clicked.
        selector: String,
    },
    /// Types `text` into the element `selector` with jQuery (`jquery_type`).
    JqueryType {
        /// CSS or jQuery selector of the target input.
        selector: String,
        /// Text written into the input through jQuery.
        text: String,
    },
    /// Sets the text of the element `selector` with jQuery
    /// (`jquery_update_text`).
    JqueryUpdateText {
        /// CSS or jQuery selector of the target input.
        selector: String,
        /// Replacement text assigned through jQuery.
        text: String,
    },
    /// Sets the attribute `attribute` of the element `selector` to `value`
    /// (`set_attribute`).
    SetAttribute {
        /// CSS or XPath locator of the modified element.
        selector: String,
        /// HTML attribute name to create or overwrite.
        attribute: String,
        /// New string value assigned to `attribute`.
        value: String,
    },
    /// Removes the attribute `attribute` of the element `selector`
    /// (`remove_attribute`).
    RemoveAttribute {
        /// CSS or XPath locator of the modified element.
        selector: String,
        /// HTML attribute name removed from the element.
        attribute: String,
    },
    /// Chooses the file `path` in the file input `selector` (`choose_file`).
    ChooseFile {
        /// CSS or XPath locator of the `<input type="file">` control.
        selector: String,
        /// Local filesystem path supplied to the file input.
        path: String,
    },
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
    TypeAlertText {
        /// Response string entered into a JavaScript `prompt()` dialog.
        text: String,
    },
    /// Empties all entries from the current origin's `localStorage` (`clear_local_storage`).
    ClearLocalStorage,
    /// Deletes a single entry by `key` from `localStorage` (`remove_local_storage_item`).
    RemoveLocalStorageItem {
        /// Storage key deleted from `window.localStorage`.
        key: String,
    },
    /// Writes or overwrites a string entry under `key` in `localStorage` (`set_local_storage_item`).
    SetLocalStorageItem {
        /// Storage key written in `window.localStorage`.
        key: String,
        /// String value stored under `key`.
        value: String,
    },
    /// Terminates the active browser tab or window (`close_window`).
    CloseWindow,
    /// Clicks the element `selector` after it is highlighted
    /// (`highlight_click`).
    HighlightClick {
        /// CSS or XPath locator highlighted before clicking.
        selector: String,
    },
    /// Spawns and activates an additional top-level browser window (`open_new_window`).
    OpenNewWindow,
    /// Invokes click on every currently displayed match for `selector` (`click_visible_elements`).
    ClickVisibleElements {
        /// CSS or XPath locator whose visible matches are clicked sequentially.
        selector: String,
    },
    /// Finds the element `selector` (`find_element`); the element is not
    /// used.
    FindElement {
        /// CSS or XPath locator queried for a single element.
        selector: String,
    },
    /// Finds the elements `selector` (`find_elements`); they are not used.
    FindElements {
        /// CSS or XPath locator queried for all matching elements.
        selector: String,
    },
    /// Clicks the element `selector` slowly (`slow_click`).
    SlowClick {
        /// CSS or XPath locator clicked with demo-mode pacing.
        selector: String,
    },
    /// Types `text` into the element `selector` like a person (`human_type`).
    HumanType {
        /// CSS or XPath locator of the input typed with human-like cadence.
        selector: String,
        /// Characters typed with randomized inter-key delays.
        text: String,
    },
    /// Clicks the element `selector` like a person (`human_click`).
    HumanClick {
        /// CSS or XPath locator clicked via humanized pointer movement.
        selector: String,
    },
    /// Clicks the element `selector` without the signs of a driver
    /// (`uc_click`).
    UcClick {
        /// CSS or XPath locator clicked in undetected-chrome mode.
        selector: String,
    },
    /// Types `text` into the element `selector` without the signs of a driver
    /// (`uc_type`).
    UcType {
        /// CSS or XPath locator of the input filled in undetected-chrome mode.
        selector: String,
        /// Characters entered without standard WebDriver input flags.
        text: String,
    },
    /// Sets the text of the element `selector` to `text` (`update_text`).
    UpdateText {
        /// CSS or XPath locator of the input whose content is replaced.
        selector: String,
        /// Replacement text written after clearing the control.
        text: String,
    },
    /// Pauses for `seconds` (`sleep`).
    Sleep {
        /// Pause duration in seconds.
        seconds: f64,
    },
    /// Clicks the element `xpath` (`click_xpath`).
    ClickXpath {
        /// Explicit XPath expression of the element to click.
        xpath: String,
    },
    /// Highlights the element `selector` (`highlight`).
    Highlight {
        /// CSS or XPath locator outlined visually on the page.
        selector: String,
    },
    /// Presses the keys `keys` in the element `selector` (`press_keys`).
    PressKeys {
        /// CSS or XPath locator receiving low-level key events.
        selector: String,
        /// Key string or special-key sequence dispatched to the element.
        keys: String,
    },
    /// Types the one-time code `code` into the element `selector`
    /// (`enter_mfa_code`).
    EnterMfaCode {
        /// CSS or XPath locator of the MFA/TOTP input field.
        selector: String,
        /// One-time verification code (or placeholder) submitted to the field.
        code: String,
    },
    /// Moves to the element `hover_selector`, then clicks the element
    /// `click_selector` (`hover_and_click`).
    HoverAndClick {
        /// Locator hovered first to reveal menus or nested controls.
        hover_selector: String,
        /// Locator clicked once the hover state is active.
        click_selector: String,
    },
    /// Sets the value of the element `selector` to `value` (`set_value`).
    SetValue {
        /// CSS or XPath locator of the form control.
        selector: String,
        /// Value assigned directly to the control's `value` property.
        value: String,
    },
    /// Makes the frame `frame` the content that the next calls act on
    /// (`set_content_to_frame`).
    SetContentToFrame {
        /// Frame CSS/XPath selector, `name` attribute, or index string.
        frame: String,
    },
    /// Makes the top document the content that the next calls act on
    /// (`set_content_to_default`).
    SetContentToDefault,
    /// Makes the parent of the current content the content that the next
    /// calls act on (`set_content_to_parent`).
    SetContentToParent,
    /// Polls until an element matching `selector` becomes visible (`wait_for_element`).
    WaitForElement {
        /// CSS or XPath locator polled until displayed.
        selector: String,
    },
    /// Asserts that the element `selector` is visible (`assert_element`).
    AssertElement {
        /// CSS or XPath locator expected to be visible.
        selector: String,
    },
    /// Asserts that the element `selector` is in the page
    /// (`assert_element_present`).
    AssertElementPresent {
        /// CSS or XPath locator expected to exist in the DOM.
        selector: String,
    },
    /// Asserts that the element `selector` is hidden
    /// (`assert_element_not_visible`).
    AssertElementNotVisible {
        /// CSS or XPath locator expected to be hidden or absent.
        selector: String,
    },
    /// Asserts that the element `selector` holds text (`assert_non_empty_text`).
    AssertNonEmptyText {
        /// CSS or XPath locator expected to contain non-whitespace text.
        selector: String,
    },
    /// Checks that the element `selector` is visible when the test ends
    /// (`deferred_assert_element`).
    DeferredAssertElement {
        /// CSS or XPath locator verified when deferred assertions flush.
        selector: String,
    },
    /// Checks that the element `selector` is in the page when the test ends
    /// (`deferred_assert_element_present`).
    DeferredAssertElementPresent {
        /// CSS or XPath locator checked for DOM presence when deferred assertions flush.
        selector: String,
    },
    /// Checks that the element `selector` holds text when the test ends
    /// (`deferred_assert_non_empty_text`).
    DeferredAssertNonEmptyText {
        /// CSS or XPath locator checked for non-empty text at deferred flush.
        selector: String,
    },
    /// Checks that the element `selector` shows `text` when the test ends
    /// (`deferred_assert_text`).
    DeferredAssertText {
        /// Substring expected in the element's text at deferred flush.
        text: String,
        /// CSS or XPath locator inspected at deferred flush.
        selector: String,
    },
    /// Checks that the element `selector` shows exactly `text` when the test
    /// ends (`deferred_assert_exact_text`).
    DeferredAssertExactText {
        /// Exact visible text required at deferred flush.
        text: String,
        /// CSS or XPath locator inspected at deferred flush.
        selector: String,
    },
    /// Asserts that the element `selector` does not show exactly `text`
    /// (`assert_exact_text_not_visible`).
    AssertExactTextNotVisible {
        /// Exact text string that must not be displayed by the element.
        text: String,
        /// CSS or XPath locator of the checked element.
        selector: String,
    },
    /// Sets the attribute `attribute` of every element `selector` to `value`
    /// (`set_attributes`).
    SetAttributes {
        /// CSS or XPath locator selecting all elements to mutate.
        selector: String,
        /// HTML attribute name assigned on every matched element.
        attribute: String,
        /// String value written to `attribute` across all matches.
        value: String,
    },
    /// Asserts that the address of the page is `url` (`assert_url`).
    AssertUrl {
        /// Exact page URL expected in the address bar.
        url: String,
    },
    /// Asserts that the address of the page holds `url` (`assert_url_contains`).
    AssertUrlContains {
        /// Substring expected within the active page URL.
        url: String,
    },
    /// Verifies that file `name` exists inside the test download folder (`assert_downloaded_file`).
    AssertDownloadedFile {
        /// Expected file name inside the browser download directory.
        name: String,
    },
    /// Saves a screenshot as the file `name` (`save_screenshot`).
    SaveScreenshot {
        /// Output PNG file name.
        name: String,
        /// Optional destination directory overriding the default log folder.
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
    OpenNewTab {
        /// Optional URL loaded immediately in the newly opened tab.
        url: Option<String>,
    },

    /// A CAPTCHA widget that a person worked in a frame (`captcha`); the
    /// provider is what the page script saw. It has no call: the generators
    /// write a comment that says to solve the widget by hand or with
    /// `solve_captcha`.
    Captcha {
        /// Detected CAPTCHA provider name (such as Cloudflare Turnstile), if identified.
        provider: Option<String>,
    },
    /// A drag with an offset (`drag_and_drop_with_offset`). `BaseCase` records
    /// the selector but not the offset, so there is no call to write.
    DragAndDropWithOffset {
        /// CSS or XPath locator of the dragged element.
        selector: String,
        /// Recorded raw offset string (`"x, y"`), when captured by the recorder.
        offset: Option<String>,
    },
    /// A download (`download_file`) of `url`, into `destination` if the
    /// recording knows it. It does not say which folder the file went to, so
    /// there is no call to write.
    DownloadFile {
        /// Remote file URL recorded for download.
        url: String,
        /// Optional output file name recorded alongside the download.
        destination: Option<String>,
    },
    /// A page saved as a PDF in the logs (`save_as_pdf_to_logs`); the
    /// recording does not hold the file name the call needs.
    SaveAsPdfToLogs,
    /// A screenshot saved as `name` in `folder` (`save_screenshot_to_folder`);
    /// `BaseCase::save_screenshot` takes a file name only.
    SaveScreenshotToFolder {
        /// Output screenshot file name.
        name: String,
        /// Optional target folder path recorded alongside `name`.
        folder: Option<String>,
    },

    /// An action whose name this crate does not know, as it was recorded.
    Unknown {
        /// Raw unrecognized action name from the recording.
        name: String,
        /// Raw target column (selector or URL) captured with the action.
        target: Option<String>,
        /// Raw value column captured with the action.
        value: Option<String>,
    },
    /// An action whose name is known but whose arguments are missing or cannot
    /// be read, as it was recorded, with what is wrong.
    Malformed {
        /// Canonical or recorded action name that failed argument parsing.
        name: String,
        /// Raw target column captured with the action.
        target: Option<String>,
        /// Raw value column captured with the action.
        value: Option<String>,
        /// Structured parse failure explaining which argument was invalid or missing.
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
    MissingTarget {
        /// Canonical name of the action missing its required target argument.
        action: String,
    },
    /// The action needs a value and has none.
    MissingValue {
        /// Canonical name of the action missing its required value argument.
        action: String,
    },
    /// Input string lacks the expected `name=content` cookie syntax.
    NotNameContent {
        /// Canonical name of the cookie action that failed parsing.
        action: String,
        /// Raw value string that did not contain a `name=content` pair.
        value: String,
    },
    /// Target string could not be parsed as comma-separated viewport dimensions.
    NotWidthHeight {
        /// Canonical name of the resize action that failed parsing.
        action: String,
        /// Raw target string expected to match `width,height`.
        target: String,
    },
    /// The value is not `x, y` or `x, y, center`.
    NotOffset {
        /// Canonical name of the offset-click action that failed parsing.
        action: String,
        /// Raw coordinate string that failed offset parsing.
        value: String,
    },
    /// `what` (a width, an index, an offset) is not a whole number in range.
    NotWholeNumber {
        /// Canonical name of the action with an out-of-range numeric field.
        action: String,
        /// Human-readable label of the numeric parameter (for example `"width"` or `"index"`).
        what: &'static str,
        /// Raw numeric token that failed integer parsing.
        text: String,
    },
    /// The text is not a number of seconds.
    NotSeconds {
        /// Canonical name of the sleep action that failed duration parsing.
        action: String,
        /// Raw text token that could not be parsed as a finite number of seconds.
        text: String,
    },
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
