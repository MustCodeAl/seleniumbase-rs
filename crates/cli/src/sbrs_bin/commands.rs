use super::*;

#[derive(Debug, usage::Subcommands)]
#[expect(
    clippy::large_enum_variant,
    reason = "one command is parsed per process, and `test` has a flag for every row of the option table"
)]
pub(crate) enum Commands {
    /// Print the sbrs version, as `sbrs --version` does.
    #[usage(help_heading = "Info and setup", example = "sbrs version")]
    Version,
    /// Upgrade sbrs (and sibling sbrs-mcp / sbrs-dev binaries) to a newer release.
    #[usage(
        alias = "update",
        help_heading = "Info and setup",
        example = "sbrs upgrade --check"
    )]
    Upgrade(UpgradeArgs),
    /// Open a URL in the browser.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs open https://example.com"
    )]
    Open {
        /// URL to open in the browser.
        #[usage(value_hint = usage::ValueHint::Url)]
        url: String,
    },
    /// Run a smoke test against a URL.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs smoke https://example.com --title-contains Example"
    )]
    Smoke {
        #[usage(value_hint = usage::ValueHint::Url, help = "URL to open or smoke-test")]
        url: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Expected substring in the page title")]
        title_contains: Option<String>,
    },
    /// Execute a Chrome DevTools Protocol command.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs cdp --cmd Browser.getVersion"
    )]
    Cdp {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CDP method name (e.g. Runtime.evaluate)")]
        cmd: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "JSON object of CDP parameters")]
        params: Option<String>,
    },
    /// Clear the browser cache via CDP.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com --user-data-dir ./profile cache-clear"
    )]
    CacheClear,
    /// Capture a screenshot of the current page.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com screenshot --path page.png"
    )]
    Screenshot {
        #[usage(
            long,
            value_hint = usage::ValueHint::FilePath, extensions("png"), help = "Output image file path (default: a new file in latest_logs/)"
        )]
        path: Option<String>,
    },
    /// Save the current page source to a file.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com save-source --path page.html"
    )]
    SaveSource {
        #[usage(
            long,
            value_hint = usage::ValueHint::FilePath, extensions("html", "htm"), help = "Output HTML file path (default: a new file in latest_logs/)"
        )]
        path: Option<String>,
    },
    /// Assert that an element exists.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com assert-element --css p"
    )]
    AssertElement {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Wait until an element contains the expected text.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com wait-for-text --css p --text 'This domain is for use in' --timeout 5"
    )]
    WaitForText {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Expected text substring to wait for")]
        text: String,
        #[usage(long, default = "10", value_hint = usage::ValueHint::Other, help = "Maximum wait time in seconds")]
        timeout: u64,
    },
    /// Hover over an element.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com hover --css p"
    )]
    Hover {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Hover over one element, then click another.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com hover-and-click --hover-css nav --click-css 'nav a'"
    )]
    HoverAndClick {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector to hover over")]
        hover_css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector to click")]
        click_css: String,
    },
    /// Select an option from a dropdown.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com select-option --css select --text Two"
    )]
    SelectOption {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Visible text of the option to select")]
        text: Option<String>,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Option value attribute")]
        value: Option<String>,
    },
    /// Drag one element onto another.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com drag-and-drop --source-css '#a' --target-css '#b'"
    )]
    DragAndDrop {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector of the element to drag")]
        source_css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector of the drop target")]
        target_css: String,
    },
    /// Click an element using CDP.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com cdp-click-element --css a"
    )]
    CdpClickElement {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Type text using CDP input injection.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com cdp-type-text --text hello"
    )]
    CdpTypeText {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Text to inject via CDP")]
        text: String,
    },
    /// Print the visible text of an element.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com text --css p"
    )]
    Text {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Print an element attribute value.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com attribute --css a --attribute href"
    )]
    Attribute {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Attribute name to read or assert")]
        attribute: String,
    },
    /// Print an element property value.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com property --css input --property value"
    )]
    Property {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Property name to read")]
        property: String,
    },

    /// Print the page title.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com title"
    )]
    Title,
    /// Print the current URL.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com url"
    )]
    Url,

    /// Delete all browser cookies.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com --user-data-dir ./profile clear-cookies"
    )]
    ClearCookies,

    /// Accept the alert that the page opens when it loads.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com accept-alert"
    )]
    AcceptAlert,
    /// Dismiss the alert that the page opens when it loads.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com dismiss-alert"
    )]
    DismissAlert,
    /// Print the text of the alert that the page opens when it loads.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com alert-text"
    )]
    AlertText,
    /// Type text into the prompt that the page opens when it loads.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com type-alert-text --text hello"
    )]
    TypeAlertText {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Text to type into the alert prompt")]
        text: String,
    },
    /// Clear the page local storage.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com --user-data-dir ./profile clear-local-storage"
    )]
    ClearLocalStorage,
    /// Print a local storage value by key.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com local-storage-get --key theme"
    )]
    LocalStorageGet {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Storage key")]
        key: String,
    },
    /// Set a local storage key/value pair.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com --user-data-dir ./profile set-local-storage-item --key theme --value dark"
    )]
    SetLocalStorageItem {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Storage key")]
        key: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Value to store in local storage")]
        value: String,
    },
    /// Remove a local storage entry by key.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com --user-data-dir ./profile remove-local-storage-item --key theme"
    )]
    RemoveLocalStorageItem {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Storage key")]
        key: String,
    },
    /// Print the cookies of the current page as JSON (the line starts with Cookies:).
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com cookies"
    )]
    Cookies,
    /// Patch a chromedriver binary to reduce detection surface.
    #[usage(
        help_heading = "Drivers, grid and servers",
        example = "sbrs patch-chromedriver --path ./chromedriver"
    )]
    PatchChromedriver {
        #[usage(long, value_hint = usage::ValueHint::ExecutablePath, help = "Path to the chromedriver binary")]
        path: String,
        /// Inspect automation markers without patching the binary.
        #[usage(
            long,
            bool_value,
            help = "Inspect automation markers without modifying the binary"
        )]
        inspect: bool,
        /// Restore the binary from its `<binary>.orig` backup instead of patching.
        #[usage(long, bool_value, help = "Restore the binary from its .orig backup")]
        restore: bool,
        /// Named patch preset (`balanced`, `all`, `aggressive`, `chrome-binary`).
        #[usage(long, value_enum, help = "Named patch preset to apply (default: all)")]
        preset: Option<PatchPresetArg>,
    },
    /// Patch a Chrome/Chromium binary for native-level spoofing.
    #[usage(
        help_heading = "Drivers, grid and servers",
        example = "sbrs patch-chrome --path ./chrome --cache-dir ./patched"
    )]
    PatchChrome {
        #[usage(long, value_hint = usage::ValueHint::ExecutablePath, help = "Path to the Chrome/Chromium binary")]
        path: String,
        /// Directory where the patched copy is cached.
        #[usage(long, value_hint = usage::ValueHint::DirPath, help = "Directory where patched binaries are cached (SB_PATCH_CACHE_DIR)")]
        cache_dir: Option<String>,
        /// Inspect markers on the source executable without writing a patched copy.
        #[usage(
            long,
            bool_value,
            help = "Inspect automation markers without writing a patched copy"
        )]
        inspect: bool,
        /// Named patch preset (`balanced`, `all`, `aggressive`, `chrome-binary`).
        #[usage(
            long,
            value_enum,
            help = "Named patch preset to apply (default: chrome-binary)"
        )]
        preset: Option<PatchPresetArg>,
        /// Also inspect or patch discovered companion libraries (macOS Framework, Windows DLL, Linux .so).
        #[usage(
            long = "with-companions",
            bool_value,
            help = "Also inspect or patch discovered companion libraries"
        )]
        with_companions: bool,
    },
    /// Run a small forward proxy on this machine (HTTP and CONNECT, no authentication).
    ///
    /// Point a browser at it with the global --proxy option. `CONNECT host:port` becomes a
    /// tunnel, so HTTPS passes through untouched; an absolute `http://` request is sent to
    /// its host once and the connection closed. It listens on 127.0.0.1:8899 unless told
    /// otherwise, and a request head over 64 KiB, more than 256 connections at once and 30
    /// seconds without a byte are refused or cut. Each request is logged at INFO
    /// (SB_LOG_LEVEL=info). Ctrl-C or SIGTERM stops it with status 0.
    #[usage(
        help_heading = "Drivers, grid and servers",
        example = "sbrs proxy --port 8899"
    )]
    Proxy(args::tools::ProxyArgs),
    /// Download Selenium Server 4, the jar that `grid-hub` and `grid-node` run.
    ///
    /// `sbrs download server` saves selenium-server-VERSION.jar in ./downloaded_drivers/ and
    /// prints its path and SHA-256. The release this build pins is checked against its
    /// checksum; another one is not.
    #[usage(
        help_heading = "Drivers, grid and servers",
        example = "sbrs download server"
    )]
    Download(args::tools::DownloadArgs),

    /// Encrypt text with a passphrase (AES-256-GCM); read from stdin if TEXT is omitted.
    ///
    /// The passphrase comes from the SB_ENCRYPTION_KEY environment variable, never
    /// from an argument, so it stays out of shell history and process listings.
    /// Python's `sbrs obfuscate` is the same command.
    ///
    /// With no TEXT and a terminal on standard input it prompts as Python's `obfuscate`
    /// does: the text and its verification are read without echo, the token is printed
    /// with the line that decrypts it in a test, and it asks again until Ctrl-C. When
    /// SB_ENCRYPTION_KEY is not set it asks once for the passphrase (twice, to catch a
    /// typo), without echo; the passphrase is never printed or saved.

    #[usage(alias = "obfuscate")]
    #[usage(help_heading = "Security", example = "sbrs encrypt 'my secret'")]
    Encrypt {
        /// The text to encrypt.
        #[usage(value_hint = usage::ValueHint::Other)]
        text: Option<String>,
    },
    /// Decrypt a token made by `sbrs encrypt`; read from stdin if TOKEN is omitted.
    /// Python's `sbrs unobfuscate` is the same command.
    ///
    /// With no TOKEN and a terminal on standard input it asks for a token on the screen,
    /// prints the text and asks again until Ctrl-C, as Python's `unobfuscate` does. When
    /// SB_ENCRYPTION_KEY is not set it asks once for the passphrase, without echo.

    #[usage(alias = "unobfuscate")]
    #[usage(help_heading = "Security", example = "sbrs decrypt TOKEN")]
    Decrypt {
        /// The token to decrypt.
        #[usage(value_hint = usage::ValueHint::Other)]
        token: Option<Secret>,
    },
    /// Finish a test run and write its reports, or show the runs of a results database.
    ///
    /// `sbrs report finish` ends the run of the current folder: the dashboard, the HTML report
    /// and the JUnit XML are written a last time. Use it after a plain `cargo test`, which
    /// leaves the live dashboard going; `sbrs test` finishes its run by itself. `sbrs report
    /// history` lists the runs recorded in a results database (a build with the `turso`
    /// feature).
    #[usage(
        help_heading = "Info and setup",
        example = "sbrs report finish --html report.html"
    )]
    Report(args::report::ReportArgs),
    /// Run a diagnostic check on the environment and configuration.
    ///
    /// Prints the settings in effect, the selected browser (`--browser` or `SB_BROWSER`,
    /// defaulting to Chrome), the patch cache (for Chromium browsers) and the matching
    /// WebDriver binary (`chromedriver`, `geckodriver`, `msedgedriver`, or `safaridriver`),
    /// with a hint for anything that needs a fix. Exits with status 1 when the browser is
    /// missing or when a version-locked driver (`chromedriver` or `msedgedriver`) does not
    /// match the installed browser, and with 0 otherwise. A missing driver is only a hint,
    /// since the pure CDP engine needs none. `--warn-only` prints the same and always exits
    /// with 0.
    /// `--fix` installs a missing or mismatched driver for the selected browser and creates
    /// a missing patch-cache directory for Chromium browsers. It does not install a browser
    /// and does not patch binaries. A problem it repairs is not a failure; one it cannot
    /// repair still is.
    #[usage(
        help_heading = "Info and setup",
        example = "sbrs doctor",
        example = "sbrs --browser firefox doctor",
        example = "sbrs doctor --fix"
    )]
    Doctor(DoctorArgs),
    /// Print one short line for a shell prompt: the selected browser's major
    /// version and whether a matching WebDriver is at hand.
    ///
    /// Prints `chrome 155 ✓driver` (or `firefox 148 ✓driver`, `edge 159 ✓driver`,
    /// `brave 159 ✓driver`, `safari 26 ✓driver`, etc., selected by `--browser` or
    /// `SB_BROWSER`), with `✗driver` when the driver is missing or of another
    /// version and `?driver` when its version cannot be read. It starts no
    /// browser and uses no network: versions come from files (a macOS app's
    /// Info.plist, the version folder beside the executable), and one that only
    /// `--version` tells is cached for ten minutes in the user cache folder.
    /// Prints nothing and exits with 0 when no browser is found; `--verbose`
    /// says why on standard error. Drivers are looked up in their env var
    /// (`CHROMEDRIVER_PATH`, `GECKODRIVER_PATH`, `MSEDGEDRIVER_PATH`,
    /// `SAFARIDRIVER_PATH`), `downloaded_drivers/`, and `PATH`.
    #[usage(
        help_heading = "Info and setup",
        example = "sbrs prompt",
        example = "sbrs --browser firefox prompt --verbose"
    )]
    Prompt(PromptArgs),
    /// Assert that an element contains the expected text.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com assert-text-visible --css p --text 'This domain is for use in'"
    )]
    AssertTextVisible {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Expected visible text")]
        text: String,
    },
    /// Assert that an element does not contain the given text.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com assert-text-not-visible --css p --text Error"
    )]
    AssertTextNotVisible {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Text that should not be visible")]
        text: String,
    },
    /// Assert an element attribute equals an expected value.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com assert-attribute --css a --attribute href --value https://iana.org/domains/example"
    )]
    AssertAttribute {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Attribute name to read or assert")]
        attribute: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Expected attribute value")]
        value: String,
    },
    /// Assert the page title contains the expected text.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com assert-title --text Example"
    )]
    AssertTitle {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Expected page title substring")]
        text: String,
    },
    /// Wait until the document readyState is complete.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com wait-for-ready-state-complete"
    )]
    WaitForReadyStateComplete,
    /// Print the browser window position.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com window-position"
    )]
    WindowPosition,
    /// Print whether an element is visible.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com is-element-visible --css p"
    )]
    IsElementVisible {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Print whether the expected text is visible in an element.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com is-text-visible --css p --text domain"
    )]
    IsTextVisible {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Expected text to check")]
        text: String,
    },
    /// Wait until an element is no longer visible.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com wait-for-element-not-visible --css '#spinner' --timeout 5"
    )]
    WaitForElementNotVisible {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, default = "10", value_hint = usage::ValueHint::Other, help = "Maximum wait time in seconds")]
        timeout: u64,
    },
    /// Save browser cookies to a JSON file.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com save-cookies --file cookies.json"
    )]
    SaveCookies {
        #[usage(long, value_hint = usage::ValueHint::FilePath, extensions("json"), help = "JSON file to save cookies to")]
        file: String,
    },
    /// Load browser cookies from a JSON file.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com --user-data-dir ./profile load-cookies --file cookies.json"
    )]
    LoadCookies {
        #[usage(long, value_hint = usage::ValueHint::FilePath, extensions("json"), help = "JSON file to load cookies from")]
        file: String,
    },
    /// Highlight an element, then click it.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com highlight-click --css a"
    )]
    HighlightClick {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Print whether a checkbox is checked.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com is-checked --css '#agree'"
    )]
    IsChecked {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Check a checkbox only if it is unchecked.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com check-if-unchecked --css '#agree'"
    )]
    CheckIfUnchecked {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Uncheck a checkbox only if it is checked.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com uncheck-if-checked --css '#agree'"
    )]
    UncheckIfChecked {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Wait until an element is present in the DOM.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com wait-for-element-present --css p --timeout 5"
    )]
    WaitForElementPresent {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, default = "10", value_hint = usage::ValueHint::Other, help = "Maximum wait time in seconds")]
        timeout: u64,
    },
    /// Append text to an input or textarea.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com add-text --css '#name' --text hello"
    )]
    AddText {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Text to append to the element")]
        text: String,
    },
    /// Send keystrokes to an element.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com send-keys --css '#name' --text hello"
    )]
    SendKeys {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Keys to send to the element")]
        text: String,
    },
    /// Print the value of a form element.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com value --css '#name'"
    )]
    Value {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Click all visible elements matching a selector.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com click-visible-elements --css button"
    )]
    ClickVisibleElements {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Wait for an alert that the page opens, then accept it.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com wait-for-and-accept-alert --timeout 5"
    )]
    WaitForAndAcceptAlert {
        #[usage(long, default = "10", value_hint = usage::ValueHint::Other, help = "Maximum wait time in seconds")]
        timeout: u64,
    },
    /// Wait for an alert that the page opens, then dismiss it.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com wait-for-and-dismiss-alert --timeout 5"
    )]
    WaitForAndDismissAlert {
        #[usage(long, default = "10", value_hint = usage::ValueHint::Other, help = "Maximum wait time in seconds")]
        timeout: u64,
    },
    /// Print whether a link with the given text is visible.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com is-link-text-visible --text 'More information...'"
    )]
    IsLinkTextVisible {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Exact link text to check")]
        text: String,
    },
    /// Print whether a link containing the given text is visible.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com is-partial-link-text-visible --text 'More info'"
    )]
    IsPartialLinkTextVisible {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Link text substring to check")]
        text: String,
    },
    /// Assert a link with the given text is visible.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com assert-link-text --text 'More information...'"
    )]
    AssertLinkText {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Exact link text to assert")]
        text: String,
    },
    /// Click a link containing the given text.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com click-partial-link-text --text 'More info'"
    )]
    ClickPartialLinkText {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Link text substring to click")]
        text: String,
    },
    /// Type text with human-like timing and noise.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com human-type --css '#q' --text hello"
    )]
    HumanType {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Text to type with humanized timing")]
        text: String,
    },
    /// Click an element with human-like timing and noise.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com human-click --css a"
    )]
    HumanClick {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Smoothly scroll an element into view.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com smooth-scroll-to --css footer"
    )]
    SmoothScrollTo {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Perform a UC-mode click on an element.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --uc --url https://example.com uc-click --css a"
    )]
    UcClick {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
    },
    /// Perform UC-mode typing into an element.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --uc --url https://example.com uc-type --css '#q' --text hello"
    )]
    UcType {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "CSS selector for the target element")]
        css: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Text to type in UC mode")]
        text: String,
    },
    /// Solve the CAPTCHA on the page and check that it cleared.
    ///
    /// Finds a Turnstile, reCAPTCHA, hCaptcha, Friendly Captcha or DataDome widget (in the
    /// page, its shadow roots and readable frames), waits for it to stand still, presses it
    /// along a human pointer path and waits for the page to show a result, pressing again up to
    /// three times if the page could show one and did not. It then checks what you expect of the
    /// page: text of the site's own page and a clearance cookie. Needs `--cdp` or `--uc`.
    #[usage(
        help_heading = "Security",
        example = "sbrs --uc --url https://nowsecure.nl solve-captcha --expect-text nowsecure --expect-cookie cf_clearance"
    )]
    SolveCaptcha {
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Text that must be on the page afterwards (any letter case)")]
        expect_text: Option<String>,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Cookie the browser must hold afterwards, such as cf_clearance")]
        expect_cookie: Option<Secret>,
        #[usage(long, default = "30", value_hint = usage::ValueHint::Other, help = "Seconds to wait for the expected text")]
        wait: u64,
    },

    /// Download a driver or a browser into ./downloaded_drivers/ (Python's `sbrs get`).
    ///
    /// Without a version, chromedriver and edgedriver match the installed browser's
    /// major version (honoring `--browser` / `SB_BROWSER`, so `--browser brave`,
    /// `--browser opera`, `--browser vivaldi`, and `--browser chromium` match that
    /// browser's major version, `--browser edge` downloads msedgedriver, and
    /// `--browser firefox` downloads geckodriver), and geckodriver fetches the newest
    /// release. uc_driver is chromedriver patched for UC mode; cft, chs and chromium
    /// are browsers, and chromium takes a snapshot --revision instead of a version.
    #[usage(alias = "get")]
    #[usage(
        help_heading = "Drivers, grid and servers",
        example = "sbrs install chromedriver latest",
        example = "sbrs --browser brave install chromedriver"
    )]
    Install {
        /// The program: chromedriver, uc_driver, geckodriver (or firefoxdriver), edgedriver
        /// (or msedgedriver), or the browsers cft, chs and chromium.
        #[usage(value_enum)]
        driver: DriverArg,
        /// Also copy the driver into the folder named by SB_DRIVER_PATH_DIR (else /usr/local/bin).
        /// Never uses sudo and never replaces a symbolic link. Drivers only.
        #[usage(short = 'p', long, bool_value)]
        path: bool,
        /// The Chromium snapshot to take (chromium only); the newest when left out.
        #[usage(long, value_name = "REVISION", value_hint = usage::ValueHint::Other)]
        revision: Option<u64>,
        /// Override driver download directory.
        #[usage(long, visible_alias = "dir", value_hint = usage::ValueHint::DirPath)]
        download_dir: Option<String>,
        /// Override driver PATH install directory (SB_DRIVER_PATH_DIR).
        #[usage(long, value_hint = usage::ValueHint::DirPath)]
        install_dir: Option<String>,
        /// A version word (stable, beta, dev, canary, latest, previous, mlatest, browser, keep),
        /// a major version, a full build,
        /// or for geckodriver a version such as 0.36.0.
        #[usage(complete = install_version_candidates)]
        version: Option<String>,
    },
    /// Inspect installed browsers and WebDrivers, sync matching drivers, or clean stale downloads.
    ///
    /// Covers Chrome, Chromium, Edge, Firefox, Safari, Brave, Opera, Vivaldi, Comet,
    /// Chrome for Testing (cft), and chrome-headless-shell (chs). Use `--browser`
    /// or `SB_BROWSER` to scope `list` or `sync` to a single browser.
    #[usage(
        alias = "driver",
        help_heading = "Drivers, grid and servers",
        example = "sbrs drivers list",
        example = "sbrs drivers sync --dry-run",
        example = "sbrs drivers clean"
    )]
    Drivers(DriversArgs),
    /// Run the project's tests, or one example, through Cargo or cargo-nextest.
    ///
    /// Every option of Python SeleniumBase's pytest plugin is a flag of `test`, in each of
    /// its spellings (`--no-sandbox`, `--no_sandbox`, `--dcsp`): the flags reach the tests
    /// as SB_* environment variables, which a test that loads `Settings` reads. The options
    /// before the command (`sbrs --headless --browser firefox test`) reach them too, and a
    /// flag after it wins. `--plugin` reaches them as SB_PLUGINS, with the plugins the
    /// settings file and the variable already turn on; `--plugin-opt` cannot be passed
    /// on, so `sbrs test` refuses it.
    ///
    /// `-k` and `-m` select tests as pytest does (a marker is a module name), `-n` sets
    /// how many run at once, `--list` lists them, `--sbdb`, `--debug-on-start` and
    /// `--debug-on-exit` stop in a prompt (one test at a time, output shown), `--reruns N` runs a
    /// failing test again, and `--archive-logs` keeps the old latest_logs folder, which a run
    /// otherwise empties. `-c FILE` (or `--settings-file`) names the settings file the
    /// tests read.
    ///
    /// `sbrs test` starts the run of the tests before Cargo and ends it after: `--dashboard`
    /// writes dashboard.html (live while the tests run), `--html PATH` and `--junit-xml PATH`
    /// write a report, `--alluredir DIR` Allure results (the tested crate needs the library's
    /// `allure` feature), `--show-report` opens the report in a browser window and waits until
    /// it is closed, and `--with-db-reporting` records the run in the results database. The
    /// exit status is Cargo's, or 1 when a report could not be written. After a plain `cargo
    /// test` use `sbrs report finish`.

    #[usage(
        help_heading = "Tests",
        example = "sbrs test login",
        example = "sbrs test -k 'login and not slow' --runner nextest --headless --browser firefox"
    )]
    Test(TestArgs),
    /// Print how Python SeleniumBase's behave options map to `sbrs test`.
    #[usage(help_heading = "Tests", example = "sbrs bdd-options")]
    BddOptions,
    /// List the browser options: each flag, its `SB_*` variable and its key in the settings file.
    ///
    /// The same options can be set in the settings file, in the environment and with these
    /// flags; the command line wins over the environment, which wins over the file.
    /// `--env` lists the environment variables instead, those of `sbrs-mcp` too. `--markdown`
    /// prints the table for the documentation, and `--all` adds the options of the test run
    /// (`sbrs test`).
    #[usage(
        help_heading = "Info and setup",
        example = "sbrs options",
        example = "sbrs options --markdown"
    )]
    Options(browser_flags::OptionsArgs),
    /// List the common methods of the test API, as they are called on `sb`.
    ///
    /// Python SeleniumBase's `sbase methods` in Rust spelling: the methods most tests use
    /// (`sb.open(url)`, `sb.click(selector)`, `sb.assert_text(text, selector)`, ...), each
    /// with what it does. The whole API is in `cargo doc --open`, and docs/why-rust/parity.mdx maps
    /// Python's names to it.
    #[usage(help_heading = "Info and setup", example = "sbrs methods")]
    Methods,

    /// Start, stop, restart or check a Selenium Grid hub.
    ///
    /// Needs a Selenium Server jar: --jar, SB_SELENIUM_SERVER_JAR, or the newest one in
    /// downloaded_drivers/ (`sbrs download server` saves one there). This command downloads
    /// nothing. The
    /// process record and log are kept in a folder of your own (SB_GRID_DIR).
    #[usage(alias = "grid_hub")]
    #[usage(
        help_heading = "Drivers, grid and servers",
        example = "sbrs grid-hub start",
        example = "sbrs grid_hub start -v --timeout 120"
    )]
    GridHub(GridArgs),
    /// Start, stop, restart or check a Selenium Grid node.
    ///
    /// A node registers with the hub named by `--hub`, or with this machine's.
    #[usage(alias = "grid_node")]
    #[usage(
        help_heading = "Drivers, grid and servers",
        example = "sbrs grid-node start",
        example = "sbrs grid-node start --hub 127.0.0.1"
    )]
    GridNode(GridArgs),
    /// Write the actions of a JSON scenario in another language.
    ///
    /// Rewrites each step's `action` (`click`, `open`, ...) with the translation
    /// dictionary and changes nothing else in the file; the steps keep running,
    /// because a scenario can be read in any of the languages. Python
    /// SeleniumBase translates Python test files; a Rust test is compiled code,
    /// so this translates the portable JSON scenario instead.
    ///
    /// The language is a flag, `--en`, `--zh`, `--nl`, `--fr`, `--it`, `--ja`, `--ko`,
    /// `--pt`, `--ru` or `--es` (also by name: `--spanish`). The action is `-p`/`--print`
    /// (the default), `-o`/`--overwrite` or `-c`/`--copy`; `-p` may go with one of the other
    /// two. `-n` numbers the printed lines.
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs translate scenario.json --zh -p -n",
        example = "sbrs translate scenario.json --es --copy"
    )]
    Translate(args::content::TranslateArgs),
    /// Create a folder with a runnable browser-test suite.
    ///
    /// Names are relative to the current directory and use letters, digits, `_`,
    /// `-` and `.`, with `/` between folders. Nothing is overwritten unless
    /// `--force` is given.
    ///
    /// The folder is one Cargo test target (`tests/<folder>/main.rs`) with example tests
    /// that use the rstest `sb` fixture, a parameterized test and a pure CDP test.
    /// `--bdd` adds a Gherkin scenario that runs on the built-in steps, and `--gha` a
    /// GitHub Actions workflow in `.github/workflows/` of the current folder.

    #[usage(help_heading = "Files and generators", example = "sbrs mkdir ui_tests")]
    Mkdir(args::generators::MkdirArgs),
    /// Create a browser-test file.
    ///
    /// The name follows the same rules as `mkdir`; `.rs` is added when missing.
    /// An existing file is never overwritten unless `--force` is given.
    ///
    /// The test uses the rstest `sb` fixture unless a syntax flag says otherwise: `--pf`
    /// (the default), `--bc` (a BaseCase made and quit by hand), `--cm` (the
    /// run_browser_test closure), `--dc` (the pure CDP `sb_cdp` fixture) or `--dm` (a pure
    /// CDP browser launched by hand). A language flag (`--en`, `--zh`, `--nl`, `--fr`,
    /// `--it`, `--ja`, `--ko`, `--pt`, `--ru`, `--es`) localises the strings it types and
    /// expects. `--rec` adds a recorder breakpoint for Recorder Mode, and `--uc` and
    /// `--cdp` write a basic test for UC Mode and for pure CDP.

    #[usage(alias = "new")]
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs mkfile tests/login.rs"
    )]
    Mkfile(args::generators::MkfileArgs),
    /// Launch the Commander, a terminal app (needs a build with the `tui` feature).
    ///
    /// Lists the tests and examples under PATH and runs the one you pick with `cargo test
    /// --test NAME` or `cargo run --example NAME`, then shows the end of the output. PATH is a
    /// project folder, a folder of test files or one test file; by default the `tests/` and
    /// `examples/` folders of the current folder. `-k FILTER` starts with the list narrowed to
    /// the names that contain FILTER, as `/` does in the app.
    ///
    /// Python's `gui` is the same command, and its window is a terminal app here.

    #[usage(alias = "gui")]
    #[usage(
        help_heading = "Tests",
        example = "sbrs commander",
        example = "sbrs gui tests -k login"
    )]
    Commander {
        /// A project folder, a folder of test files, or one test file.
        #[usage(value_hint = usage::ValueHint::AnyPath)]
        #[cfg_attr(
            not(feature = "tui"),
            expect(dead_code, reason = "only the terminal app reads it")
        )]
        path: Option<String>,
        /// Start with the list narrowed to the names that contain FILTER.
        #[usage(short = 'k', value_name = "FILTER", value_hint = usage::ValueHint::Other)]
        #[cfg_attr(
            not(feature = "tui"),
            expect(dead_code, reason = "only the terminal app reads it")
        )]
        filter: Option<String>,
    },
    /// Launch the Case Plans Generator, a terminal app (needs a build with the `tui` feature).
    ///
    /// Lists the tests under PATH and creates, edits and saves a case plan for
    /// each, `case_plans/<test>.md` next to its file, and writes a summary of the
    /// plans to `case_summary.md`. PATH is a folder of tests or one test file;
    /// by default the `tests/` and `examples/` folders of the current folder. `-k FILTER`
    /// starts with the list narrowed to the tests whose id contains FILTER, as `/` does in
    /// the app.
    ///
    /// The Python command opens a Tkinter window; this one runs in the terminal.
    #[usage(alias = "case-plans")]
    #[usage(alias = "case_plans")]
    #[usage(
        help_heading = "Tests",
        example = "sbrs caseplans --starter",
        example = "sbrs case_plans tests -k login"
    )]
    Caseplans {
        /// A folder of tests, or one test file.
        #[usage(value_hint = usage::ValueHint::AnyPath)]
        #[cfg_attr(
            not(feature = "tui"),
            expect(dead_code, reason = "only the terminal app reads it")
        )]
        path: Option<String>,
        /// Start with the list narrowed to the tests whose id contains FILTER.
        #[usage(short = 'k', value_name = "FILTER", value_hint = usage::ValueHint::Other, conflicts("--starter"))]
        #[cfg_attr(
            not(feature = "tui"),
            expect(dead_code, reason = "only the terminal app reads it")
        )]
        filter: Option<String>,

        /// Write the starter checklist `CASE_PLANS.md` instead; this needs no
        /// `tui` feature.
        #[usage(long, bool_value, conflicts("path"))]
        starter: bool,
    },
    /// Launch the Behave Commander, a terminal app (needs a build with the `tui` feature).
    ///
    /// Lists the `.feature` files under PATH with their scenarios, runs the ones
    /// you mark with `cargo test` and shows the results. PATH is
    /// a folder of feature files or one file; by default `features`.
    ///
    /// A scenario is matched to the test your project binds to it with rstest-bdd:
    /// one with no test named after it is reported as undefined. The Python
    /// command opens a Tkinter window; this one runs in the terminal.
    #[usage(help_heading = "Tests", example = "sbrs bdd features")]
    Bdd {
        /// A folder of feature files, or one `.feature` file.
        #[usage(value_hint = usage::ValueHint::AnyPath, extensions("feature"))]
        #[cfg_attr(
            not(feature = "tui"),
            expect(dead_code, reason = "only the terminal app reads it")
        )]
        path: Option<String>,
        /// Prompt for a name, a title and scenarios and write a new feature
        /// file instead; this needs no `tui` feature.
        #[usage(long, bool_value, conflicts("path"))]
        new: bool,
    },
    /// Print a file, with a line number in front of every line if you ask for it.
    ///
    /// The text is shown as it is: there is no syntax highlighting (Python's `sbase print`
    /// has it), and bytes that are not UTF-8 are shown as U+FFFD.
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs print tests/login.rs -n"
    )]
    Print(args::content::PrintArgs),
    /// Move the selectors of a Rust test into page objects in `page_objects.rs`.
    ///
    /// Python's `sbase extract-objects`, for a Rust test. FILE is read for the string literals
    /// that are the selector of a call (`sb.click("#go")`, `sb.type_text("#user", "ada")`,
    /// `sb.assert_text("Hi", "h1")`, `sb.drag_and_drop(".a", ".b")`; `sbrs methods` lists the
    /// common calls), and each one becomes a constant of a module of `page_objects.rs` in the
    /// folder of FILE: one module for each page that the test opens, named with the words of
    /// its URL (`pub mod example_com_login`, and `page` before any `open`), one constant for
    /// each selector, named with the words of the selector (`pub const USER: &str = "#user";`,
    /// `_2` after a name that is taken). A `page_objects.rs` that is there is added to; one that
    /// `sbrs` did not write is refused. FILE is not changed: `inject-objects` does that.
    #[usage(alias = "extract_objects")]
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs extract-objects tests/login.rs"
    )]
    ExtractObjects(args::objects::ExtractObjectsArgs),
    /// Replace the selectors of a Rust test with the page objects of `page_objects.rs`.
    ///
    /// Python's `sbase inject-objects`, for a Rust test. Every selector of FILE that has a
    /// page object (made by `extract-objects`) is written as `page_objects::<page>::NAME`, and
    /// `mod page_objects;` is declared above the first item of the file. A selector that has
    /// no page object stays as it is. With `-c`, the selector is added as a comment at the end
    /// of each line that changed, as `// "#user"`.
    #[usage(alias = "inject_objects")]
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs inject-objects tests/login.rs -c"
    )]
    InjectObjects(args::objects::InjectObjectsArgs),
    /// Put the selectors back where a Rust test uses page objects.
    ///
    /// Python's `sbase revert-objects`, for a Rust test: the undo of `inject-objects`. Every
    /// `page_objects::<page>::NAME` of FILE is replaced by the selector it stands for, and the
    /// `mod page_objects;` line goes when the file uses no page object any more. Extract,
    /// inject and revert give the original file back byte for byte. With `-c` the comments
    /// that `inject-objects -c` appended are taken off as well (Python's `-c` keeps them);
    /// without it they stay. `page_objects.rs` is kept.
    #[usage(alias = "revert_objects")]
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs revert-objects tests/login.rs -c"
    )]
    RevertObjects(args::objects::RevertObjectsArgs),
    /// Turn the selectors of a Rust test into page objects: extract-objects, then inject-objects.
    ///
    /// Python's `sbase objectify`, for a Rust test: FILE is read as `extract-objects` reads it,
    /// the page objects are written to `page_objects.rs` next to it, and the selectors of FILE
    /// are replaced by them as `inject-objects` does (`-c` adds the selector as a comment to
    /// each line that changes). `revert-objects` undoes it. This replaces the starter
    /// `page_object.rs` that `sbrs objectify` used to write.
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs objectify tests/login.rs -c"
    )]
    Objectify(args::objects::InjectObjectsArgs),
    /// Create a test that builds a slide deck.
    ///
    /// The name follows the same rules as `mkfile`; `.rs` is added when missing. The test
    /// uses the rstest `sb` fixture and builds three slides with `create_presentation`,
    /// `add_slide` and `begin_presentation` (theme `serif`, transition `slide`). A language
    /// flag (`--en`, `--zh`, `--nl`, `--fr`, `--it`, `--ja`, `--ko`, `--pt`, `--ru`, `--es`)
    /// writes the text of the slides in that language. An existing file is never overwritten
    /// unless `--force` is given.
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs mkpres tests/deck.rs --es"
    )]
    Mkpres(args::content::MkpresArgs),
    /// Create a test that shows a chart on a slide.
    ///
    /// As `mkpres`, with a pie chart made by `create_pie_chart` and `add_data_point` and put
    /// on a slide with `extract_chart` (theme `sky`, transition `slide`).
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs mkchart tests/chart.rs --ja"
    )]
    Mkchart(args::content::MkchartArgs),
    /// Convert an exported Selenium WebDriver test (Python) into a Rust test.
    ///
    /// Python's `sbase convert` for a Selenium IDE or Katalon Recorder export: reads FILE.py
    /// as Selenium WebDriver code and writes FILE_SB.rs next to it. The original is kept, and
    /// an existing FILE_SB.rs is never replaced unless `--force` is given. What could not be
    /// converted stays as a placeholder comment in the file and is listed on standard error; if a
    /// statement could not be read at all the exit status is 1. `import-python` converts
    /// any Python source and writes where you say.
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs convert login.py"
    )]
    Convert(args::content::ConvertArgs),
    /// Create a new test file with the Recorder: record your actions in a browser, then save them as a test.
    ///
    /// Python's `sbase mkrec` (also `codegen` and `record`). Starts a browser in Recorder
    /// Mode, opening --url first when it is given, and waits: type `c` and press Enter at the
    /// prompt, or press SHIFT+ESC in the browser with --ee. The recording is written to
    /// `recordings/NAME_rec.rs` and `recordings/NAME_rec.json`, shown, and copied to FILE.
    #[usage(
        visible_aliases = ["codegen", "record"],
        help_heading = "Record and replay",
        example = "sbrs mkrec new_test.rs --url seleniumbase.io/demo_page"
    )]
    Mkrec {
        #[usage(value_hint = usage::ValueHint::FilePath, extensions("rs"), help = "The test file to create (FILE.rs)")]
        file: String,
        #[usage(long, bool_value, help = "Overwrite the file when it exists")]
        overwrite: bool,
        #[usage(
            long = "gherkin",
            bool_value,
            help = "Also write the recording as a Gherkin feature (same as --rec-gherkin)"
        )]
        gherkin: bool,
    },
    /// Launch the Recorder, a terminal app (needs a build with the `tui` feature).
    ///
    /// A form for the file name, the start page, the browser and the output format, and three
    /// actions. Record hands the terminal to `sbrs mkrec` and takes it back when the recording is
    /// over; Run starts the recorded test (`cargo test --test NAME`); Replay runs
    /// `recordings/NAME_rec.json` in a fresh browser (`sbrs replay`). `--url`, `--browser`,
    /// `--uc`, `--cdp`, `--ee`, `--rec-gherkin`, `--rec-script` and `--rec-sb-cdp` fill the form
    /// in when the app starts.
    ///
    /// Python's `sbase recorder` opens a Tkinter window; this one runs in the terminal.
    #[usage(
        help_heading = "Record and replay",
        example = "sbrs recorder",
        example = "sbrs recorder --uc --url seleniumbase.io"
    )]
    Recorder,
    /// Run a scenario file, the way to do several steps in one browser, and write an optional dashboard.
    #[usage(
        help_heading = "Tests",
        example = "sbrs run-scenario --file scenario.json"
    )]
    RunScenario {
        #[usage(long, value_hint = usage::ValueHint::FilePath, extensions("json"), help = "Scenario file to run")]
        file: String,
        #[usage(long, value_hint = usage::ValueHint::FilePath, extensions("html", "htm"), help = "Optional path to write a scenario dashboard")]
        dashboard: Option<String>,
    },
    /// Generate or install a completion script for a supported shell or IDE terminal (`warp`, `inshellisense`, `carapace`, `nushell`, `fig`).
    #[usage(
        help_heading = "Info and setup",
        example = "sbrs completions zsh --install"
    )]
    Completions {
        #[usage(
            value_enum,
            help = "Shell or IDE target (`bash`, `zsh`, `fish`, `elvish`, `powershell`, `warp`, `inshellisense`, `inshellisense-json`, `carapace`, `nushell`, `warp-workflows`, `fig`, `usage`, `man`)"
        )]
        shell: CompletionFormat,
        #[usage(
            long,
            bool_value,
            help = "Install the generated artifact into the standard user location for the target"
        )]
        install: bool,
    },
    /// Convert common SeleniumBase or Selenium Python code into a Rust test.
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs import-python login.py --output tests/login.rs"
    )]
    ImportPython {
        /// Python source file to convert.
        #[usage(value_hint = usage::ValueHint::FilePath, extensions("py"))]
        file: String,
        /// Write generated Rust to this path instead of stdout.
        #[usage(short, long, value_hint = usage::ValueHint::FilePath, extensions("rs"), help = "Output file for the generated Rust test")]
        output: Option<String>,
        /// Override source API detection.
        #[usage(
            long,
            value_enum,
            default = "auto",
            help = "Source API to assume when converting Python code"
        )]
        source: ImportSourceArg,
        /// Generated Rust test function name.
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Name of the generated test function")]
        test_name: Option<String>,
    },
    /// Convert Playwright tests or a script (JavaScript, TypeScript or Python) into Rust tests for the pure CDP engine.
    #[usage(alias = "import-pw")]
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs import-playwright login.spec.ts --output tests/login.rs"
    )]
    ImportPlaywright {
        /// Playwright source file to convert.
        #[usage(value_hint = usage::ValueHint::FilePath, extensions("js", "ts", "py"))]
        file: String,
        #[usage(short, long, value_hint = usage::ValueHint::FilePath, extensions("rs"), help = "Output file for the generated Rust tests")]
        output: Option<String>,
        #[usage(
            long,
            value_enum,
            help = "Source language (default: from the file extension, else from the content)"
        )]
        language: Option<PlaywrightLanguageArg>,
        #[usage(
            long,
            value_hint = usage::ValueHint::Other, help = "Name of the test generated for a script without test titles (default: the file name)"
        )]
        test_name: Option<String>,
    },
    /// Convert Puppeteer scripts or tests (JavaScript, TypeScript) or a Chrome Recorder JSON export into Rust tests for the pure CDP engine.
    #[usage(alias = "import-pptr")]
    #[usage(
        help_heading = "Files and generators",
        example = "sbrs import-puppeteer login.js --output tests/login.rs"
    )]
    ImportPuppeteer {
        /// Puppeteer source file (or Recorder `.json` export) to convert.
        #[usage(value_hint = usage::ValueHint::FilePath, extensions("js", "ts", "json"))]
        file: String,
        #[usage(short, long, value_hint = usage::ValueHint::FilePath, extensions("rs"), help = "Output file for the generated Rust tests")]
        output: Option<String>,
        #[usage(
            long,
            value_enum,
            help = "Source language (default: from the file extension, else from the content)"
        )]
        language: Option<PuppeteerLanguageArg>,
        #[usage(
            long,
            value_hint = usage::ValueHint::Other, help = "Name of the test generated for a script without test titles (default: the file name)"
        )]
        test_name: Option<String>,
    },

    /// Download a file from a URL (browser download with an HTTP fallback).
    #[usage(
        help_heading = "Page commands",
        example = "sbrs download-file https://example.com/report.pdf --output report.pdf"
    )]
    DownloadFile {
        #[usage(value_hint = usage::ValueHint::Url, help = "URL of the file to download")]
        url: String,
        #[usage(
            short,
            long,
            value_hint = usage::ValueHint::FilePath, help = "Output file path (defaults to the URL file name in the current directory)"
        )]
        output: Option<String>,
        #[usage(
            long,
            default = "30",
            value_hint = usage::ValueHint::Other, help = "Seconds to wait for the browser download before falling back to HTTP"
        )]
        timeout: u64,
    },
    /// Print a page to PDF and save it to disk.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs print-pdf https://example.com --output page.pdf"
    )]
    PrintPdf {
        #[usage(value_hint = usage::ValueHint::Url, help = "URL to render as a PDF")]
        url: String,
        #[usage(short, long, default = "page.pdf", value_hint = usage::ValueHint::FilePath, extensions("pdf"), help = "Output PDF file path")]
        output: String,
    },
    /// Print the text extracted from a page or PDF URL.
    #[cfg_attr(
        not(feature = "pdf"),
        expect(dead_code, reason = "a build without `pdf` only says how to get it")
    )]
    #[usage(
        help_heading = "Page commands",
        example = "sbrs pdf-text https://example.com/report.pdf"
    )]
    PdfText {
        #[usage(value_hint = usage::ValueHint::Url, help = "URL of the page or PDF to extract text from")]
        url: String,
        #[usage(long, value_hint = usage::ValueHint::FilePath, extensions("pdf"), help = "Also keep the intermediate PDF at this path")]
        save_pdf: Option<String>,
    },
    /// Assert that a page or PDF URL contains the expected text.
    #[cfg_attr(
        not(feature = "pdf"),
        expect(dead_code, reason = "a build without `pdf` only says how to get it")
    )]
    #[usage(
        help_heading = "Page commands",
        example = "sbrs assert-pdf-text https://example.com/report.pdf --text Total"
    )]
    AssertPdfText {
        #[usage(value_hint = usage::ValueHint::Url, help = "URL of the page or PDF to check")]
        url: String,
        #[usage(long, value_hint = usage::ValueHint::Other, help = "Text that must appear in the PDF")]
        text: String,
        #[usage(long, value_hint = usage::ValueHint::FilePath, extensions("pdf"), help = "Also keep the intermediate PDF at this path")]
        save_pdf: Option<String>,
    },
    /// Upload a local file into a file input.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com/upload choose-file 'input[type=file]' ./photo.png"
    )]
    ChooseFile {
        #[usage(value_hint = usage::ValueHint::Other, help = "CSS selector of the <input type=file> element")]
        selector: String,
        #[usage(value_hint = usage::ValueHint::FilePath, help = "Local file to upload")]
        file: String,
    },
    /// Run several assertions, then report every failure at once.
    ///
    /// The page they run on is the global --url, if there is one.
    #[usage(
        help_heading = "Page commands",
        example = "sbrs --url https://example.com deferred --assert element=p --assert 'text=p:This domain is for use in'"
    )]
    Deferred {
        #[usage(
            long = "assert",
            value_name = "SPEC",
            value_hint = usage::ValueHint::Other, help = "Assertion spec: element=<css>, text=<css>:<text>, title=<text>, or url=<text>"
        )]
        asserts: Vec<String>,
        #[usage(long, value_hint = usage::ValueHint::FilePath, extensions("json"), help = "JSON file containing an array of assertion specs")]
        spec: Option<String>,
    },
    /// Replay a recorded action file (recordings/NAME_rec.json) against a fresh browser.
    #[usage(
        help_heading = "Record and replay",
        example = "sbrs replay recordings/new_test_rec.json"
    )]
    Replay {
        #[usage(value_hint = usage::ValueHint::FilePath, extensions("json", "yaml"), help = "JSON or YAML action file (recordings/NAME_rec.json)")]
        file: String,
    },
    /// Launch Chrome with an open DevTools endpoint and print MCP client configs.
    ///
    /// Starts Chrome with the Pure CDP engine (no chromedriver), prints the
    /// DevTools HTTP endpoint, the browser WebSocket URL and configs for
    /// Google's chrome-devtools-mcp and Microsoft's Playwright MCP, then keeps
    /// the browser running until Ctrl+C, which closes it and exits with 0.
    /// The global --browser (chrome, chromium, edge or another Chromium
    /// browser), --headless, --headed, --user-data-dir, --proxy, --user-agent, --locale, --ad-block, --extension-dir
    /// --proxy-list and --url (the page to open once the browser runs) apply as well.
    #[usage(
        help_heading = "Drivers, grid and servers",
        example = "sbrs devtools --port 9222"
    )]
    Devtools {
        #[usage(
            long,
            default_value_t = DEFAULT_DEVTOOLS_PORT,
            default = "9222",
            value_hint = usage::ValueHint::Other, help = "DevTools port on 127.0.0.1 (0 lets Chrome pick a free one)"
        )]
        port: u16,
        #[usage(
            long,
            value_name = "PATH",
            value_hint = usage::ValueHint::ExecutablePath, help = "Browser binary to launch, such as Microsoft Edge or another Chromium browser"
        )]
        browser_path: Option<String>,
        #[usage(
            long,
            bool_value,
            help = "Print the endpoint and configs as one line of JSON instead of text"
        )]
        json: bool,
    },
    /// List the built-in plugins, or show what one declares.
    ///
    /// Plugins run inside the browsers a command starts. Turn them on by name with the
    /// global options --plugin and --plugin-opt, the SB_PLUGINS variable, or the [plugins]
    /// table of the settings file; the command line wins over SB_PLUGINS, which wins over
    /// the file. `sbrs plugin list` shows the plugins this build has.
    #[expect(
        rustdoc::broken_intra_doc_links,
        reason = "`[plugins]` is a TOML table in help text, not a rustdoc link"
    )]
    #[usage(help_heading = "Info and setup", example = "sbrs plugin list")]
    Plugin(PluginArgs),
    /// Look at a recorded trace.
    ///
    /// A trace is the folder `Page::start_trace` writes: the actions of a run, a screenshot
    /// and a copy of the page after each one, the console and the network, and index.html,
    /// the viewer, which holds all of it. `sbrs trace show` opens that viewer.
    #[usage(
        help_heading = "Record and replay",
        example = "sbrs trace show traces/checkout"
    )]
    Trace(TraceArgs),
    /// Convert recorded HAR 1.2 archives to Burp XML, Postman v2.1, cURL, or Netscape cookies.
    #[usage(
        help_heading = "Record and replay",
        example = "sbrs har convert --from capture.har --format burp-xml --out capture.xml"
    )]
    Har(HarArgs),
    /// Manage persistent named Pure CDP browser sessions (`open`, `list`, `snapshot`, `click`, `fill`, `eval`, `close`).
    ///
    /// Keeps detached Chromium browsers running across CLI invocations, storing session
    /// metadata in `~/.cache/sbrs/sessions.json` (or `$SBRS_SESSION_DIR/sessions.json`).
    #[usage(
        help_heading = "Drivers, grid and servers",
        example = "sbrs session open https://example.com --name work --headless",
        example = "sbrs session snapshot --name work"
    )]
    Session(args::session::SessionArgs),
}
