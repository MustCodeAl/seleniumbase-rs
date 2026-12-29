const completionSpec: Fig.Spec = {
  name: "sbrs",
  description: "SeleniumBaseRust CLI",
  subcommands: [
    {
      name: "version",
      description: "Print the sbrs version, as `sbrs --version` does.",
    },
    {
      name: ["upgrade", "update"],
      description: "Upgrade sbrs (and sibling sbrs-mcp / sbrs-dev binaries) to a newer release.",
      options: [
        {
          name: "--check",
          description: "Check whether a newer release is available without installing",
        },
        {
          name: "--dry-run",
          description: "Show what would be run or replaced without changing anything",
        },
        {
          name: "--version",
          description: "Target release tag or version (e.g. v0.9.0)",
          args: {
            name: "VERSION",
          },
        },
        {
          name: "--method",
          description: "Override auto-detected install method",
          args: {
            name: "METHOD",
            suggestions: ["auto", "homebrew", "mise", "binstall", "cargo", "archive"],
          },
        },
        {
          name: "--force",
          description: "Upgrade even if the current version matches the target",
        },
        {
          name: "--json",
          description: "Emit machine-readable JSON output",
        },
      ],
    },
    {
      name: "open",
      description: "Open a URL in the browser.",
      args: {
        name: "URL",
        description: "URL to open in the browser.",
      },
    },
    {
      name: "smoke",
      description: "Run a smoke test against a URL.",
      options: [
        {
          name: "--title-contains",
          description: "Expected substring in the page title",
          args: {
            name: "TITLE_CONTAINS",
          },
        },
      ],
      args: {
        name: "URL",
        description: "URL to open or smoke-test",
      },
    },
    {
      name: "cdp",
      description: "Execute a Chrome DevTools Protocol command.",
      options: [
        {
          name: "--cmd",
          description: "CDP method name (e.g. Runtime.evaluate)",
          isRequired: true,
          args: {
            name: "CMD",
          },
        },
        {
          name: "--params",
          description: "JSON object of CDP parameters",
          args: {
            name: "PARAMS",
          },
        },
      ],
    },
    {
      name: "cache-clear",
      description: "Clear the browser cache via CDP.",
    },
    {
      name: "screenshot",
      description: "Capture a screenshot of the current page.",
      options: [
        {
          name: "--path",
          description: "Output image file path (default: a new file in latest_logs/)",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
      ],
    },
    {
      name: "save-source",
      description: "Save the current page source to a file.",
      options: [
        {
          name: "--path",
          description: "Output HTML file path (default: a new file in latest_logs/)",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
      ],
    },
    {
      name: "assert-element",
      description: "Assert that an element exists.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "wait-for-text",
      description: "Wait until an element contains the expected text.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--text",
          description: "Expected text substring to wait for",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
        {
          name: "--timeout",
          description: "Maximum wait time in seconds",
          args: {
            name: "TIMEOUT",
          },
        },
      ],
    },
    {
      name: "hover",
      description: "Hover over an element.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "hover-and-click",
      description: "Hover over one element, then click another.",
      options: [
        {
          name: "--hover-css",
          description: "CSS selector to hover over",
          isRequired: true,
          args: {
            name: "HOVER_CSS",
          },
        },
        {
          name: "--click-css",
          description: "CSS selector to click",
          isRequired: true,
          args: {
            name: "CLICK_CSS",
          },
        },
      ],
    },
    {
      name: "select-option",
      description: "Select an option from a dropdown.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--text",
          description: "Visible text of the option to select",
          args: {
            name: "TEXT",
          },
        },
        {
          name: "--value",
          description: "Option value attribute",
          args: {
            name: "VALUE",
          },
        },
      ],
    },
    {
      name: "drag-and-drop",
      description: "Drag one element onto another.",
      options: [
        {
          name: "--source-css",
          description: "CSS selector of the element to drag",
          isRequired: true,
          args: {
            name: "SOURCE_CSS",
          },
        },
        {
          name: "--target-css",
          description: "CSS selector of the drop target",
          isRequired: true,
          args: {
            name: "TARGET_CSS",
          },
        },
      ],
    },
    {
      name: "cdp-click-element",
      description: "Click an element using CDP.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "cdp-type-text",
      description: "Type text using CDP input injection.",
      options: [
        {
          name: "--text",
          description: "Text to inject via CDP",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "text",
      description: "Print the visible text of an element.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "attribute",
      description: "Print an element attribute value.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--attribute",
          description: "Attribute name to read or assert",
          isRequired: true,
          args: {
            name: "ATTRIBUTE",
          },
        },
      ],
    },
    {
      name: "property",
      description: "Print an element property value.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--property",
          description: "Property name to read",
          isRequired: true,
          args: {
            name: "PROPERTY",
          },
        },
      ],
    },
    {
      name: "title",
      description: "Print the page title.",
    },
    {
      name: "url",
      description: "Print the current URL.",
    },
    {
      name: "clear-cookies",
      description: "Delete all browser cookies.",
    },
    {
      name: "accept-alert",
      description: "Accept the alert that the page opens when it loads.",
    },
    {
      name: "dismiss-alert",
      description: "Dismiss the alert that the page opens when it loads.",
    },
    {
      name: "alert-text",
      description: "Print the text of the alert that the page opens when it loads.",
    },
    {
      name: "type-alert-text",
      description: "Type text into the prompt that the page opens when it loads.",
      options: [
        {
          name: "--text",
          description: "Text to type into the alert prompt",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "clear-local-storage",
      description: "Clear the page local storage.",
    },
    {
      name: "local-storage-get",
      description: "Print a local storage value by key.",
      options: [
        {
          name: "--key",
          description: "Storage key",
          isRequired: true,
          args: {
            name: "KEY",
          },
        },
      ],
    },
    {
      name: "set-local-storage-item",
      description: "Set a local storage key/value pair.",
      options: [
        {
          name: "--key",
          description: "Storage key",
          isRequired: true,
          args: {
            name: "KEY",
          },
        },
        {
          name: "--value",
          description: "Value to store in local storage",
          isRequired: true,
          args: {
            name: "VALUE",
          },
        },
      ],
    },
    {
      name: "remove-local-storage-item",
      description: "Remove a local storage entry by key.",
      options: [
        {
          name: "--key",
          description: "Storage key",
          isRequired: true,
          args: {
            name: "KEY",
          },
        },
      ],
    },
    {
      name: "cookies",
      description: "Print the cookies of the current page as JSON (the line starts with Cookies:).",
    },
    {
      name: "patch-chromedriver",
      description: "Patch a chromedriver binary to reduce detection surface.",
      options: [
        {
          name: "--path",
          description: "Path to the chromedriver binary",
          isRequired: true,
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--inspect",
          description: "Inspect automation markers without modifying the binary",
        },
        {
          name: "--restore",
          description: "Restore the binary from its .orig backup",
        },
        {
          name: "--preset",
          description: "Named patch preset to apply (default: all)",
          args: {
            name: "PRESET",
            suggestions: ["balanced", "all", "aggressive", "chrome-binary"],
          },
        },
      ],
    },
    {
      name: "patch-chrome",
      description: "Patch a Chrome/Chromium binary for native-level spoofing.",
      options: [
        {
          name: "--path",
          description: "Path to the Chrome/Chromium binary",
          isRequired: true,
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--cache-dir",
          description: "Directory where patched binaries are cached (SB_PATCH_CACHE_DIR)",
          args: {
            name: "CACHE_DIR",
            template: "folders",
          },
        },
        {
          name: "--inspect",
          description: "Inspect automation markers without writing a patched copy",
        },
        {
          name: "--preset",
          description: "Named patch preset to apply (default: chrome-binary)",
          args: {
            name: "PRESET",
            suggestions: ["balanced", "all", "aggressive", "chrome-binary"],
          },
        },
        {
          name: "--with-companions",
          description: "Also inspect or patch discovered companion libraries",
        },
      ],
    },
    {
      name: "proxy",
      description: "Run a small forward proxy on this machine (HTTP and CONNECT, no authentication).",
      options: [
        {
          name: "--hostname",
          description: "The address to listen on. Anything but a loopback address makes this an open proxy for other machines, and the command says so.",
          args: {
            name: "HOST",
          },
        },
        {
          name: "--port",
          description: "The port to listen on; 0 picks a free one.",
          args: {
            name: "PORT",
          },
        },
      ],
    },
    {
      name: "download",
      description: "Download Selenium Server 4, the jar that `grid-hub` and `grid-node` run.",
      subcommands: [
        {
          name: "server",
          description: "Download the Selenium Server 4 jar that `grid-hub` and `grid-node` run.",
          options: [
            {
              name: "--version",
              description: "The release to download, such as 4.51.0 (default: the version this build pins).",
              args: {
                name: "VERSION",
              },
            },
          ],
        },
      ],
    },
    {
      name: ["encrypt", "obfuscate"],
      description: "Encrypt text with a passphrase (AES-256-GCM); read from stdin if TEXT is omitted.",
      args: {
        name: "TEXT",
        description: "The text to encrypt.",
        isOptional: true,
      },
    },
    {
      name: ["decrypt", "unobfuscate"],
      description: "Decrypt a token made by `sbrs encrypt`; read from stdin if TOKEN is omitted. Python's `sbrs unobfuscate` is the same command.",
      args: {
        name: "TOKEN",
        description: "The token to decrypt.",
        isOptional: true,
      },
    },
    {
      name: "report",
      description: "Finish a test run and write its reports, or show the runs of a results database.",
      subcommands: [
        {
          name: "finish",
          description: "Finish the test run of the current folder and write its reports.",
          options: [
            {
              name: "--dashboard",
              description: "Write the live dashboard (dashboard.html) in its final form (SB_DASHBOARD).",
            },
            {
              name: "--dash-title",
              description: "The dashboard's title; an underscore stands for a space (SB_DASH_TITLE).",
              args: {
                name: "TITLE",
              },
            },
            {
              name: "--html",
              description: "Write an HTML report to this file (SB_HTML).",
              args: {
                name: "PATH",
                template: "filepaths",
              },
            },
            {
              name: "--junit-xml",
              description: "Write a JUnit XML report to this file (SB_JUNIT_XML).",
              args: {
                name: "PATH",
                template: "filepaths",
              },
            },
            {
              name: "--archive-logs",
              description: "Keep the logs of the run in archived_logs/ instead of deleting them later (SB_ARCHIVE_LOGS).",
            },
            {
              name: "--show-report",
              description: "Open the HTML report or the dashboard in a browser window and wait until it is closed.",
            },
            {
              name: "--json",
              description: "Print what was done as JSON instead of the `-----` lines.",
            },
          ],
        },
      ],
    },
    {
      name: "doctor",
      description: "Run a diagnostic check on the environment and configuration.",
      options: [
        {
          name: "--warn-only",
          description: "Print the problems found but exit with 0 (the default exits with 1 when the browser is missing or its driver does not match it)",
        },
        {
          name: "--fix",
          description: "Apply the fixes doctor already knows how to do: install a missing or mismatched driver for the selected browser, and create a missing patch-cache directory for Chromium browsers. Does not install a browser or patch binaries",
        },
      ],
    },
    {
      name: "prompt",
      description: "Print one short line for a shell prompt: the selected browser's major version and whether a matching WebDriver is at hand.",
      options: [
        {
          name: "--format",
          description: "The line to print; placeholders {browser} {major} {driver} {mark} {driver_major}, {{ and }} for braces",
          args: {
            name: "TEMPLATE",
          },
        },
        {
          name: "--ascii",
          description: "Mark the driver with + - ? instead of ✓ ✗ ?",
        },
        {
          name: "--browser-path",
          description: "Browser executable to report on (default: browser selected by --browser / SB_BROWSER, or SB_CHROME_BIN / Chrome)",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--no-cache",
          description: "Run --version again instead of using the versions cached in the user cache folder",
        },
        {
          name: "--verbose",
          description: "Explain on standard error what was found and how",
        },
      ],
    },
    {
      name: "assert-text-visible",
      description: "Assert that an element contains the expected text.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--text",
          description: "Expected visible text",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "assert-text-not-visible",
      description: "Assert that an element does not contain the given text.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--text",
          description: "Text that should not be visible",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "assert-attribute",
      description: "Assert an element attribute equals an expected value.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--attribute",
          description: "Attribute name to read or assert",
          isRequired: true,
          args: {
            name: "ATTRIBUTE",
          },
        },
        {
          name: "--value",
          description: "Expected attribute value",
          isRequired: true,
          args: {
            name: "VALUE",
          },
        },
      ],
    },
    {
      name: "assert-title",
      description: "Assert the page title contains the expected text.",
      options: [
        {
          name: "--text",
          description: "Expected page title substring",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "wait-for-ready-state-complete",
      description: "Wait until the document readyState is complete.",
    },
    {
      name: "window-position",
      description: "Print the browser window position.",
    },
    {
      name: "is-element-visible",
      description: "Print whether an element is visible.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "is-text-visible",
      description: "Print whether the expected text is visible in an element.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--text",
          description: "Expected text to check",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "wait-for-element-not-visible",
      description: "Wait until an element is no longer visible.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--timeout",
          description: "Maximum wait time in seconds",
          args: {
            name: "TIMEOUT",
          },
        },
      ],
    },
    {
      name: "save-cookies",
      description: "Save browser cookies to a JSON file.",
      options: [
        {
          name: "--file",
          description: "JSON file to save cookies to",
          isRequired: true,
          args: {
            name: "FILE",
            template: "filepaths",
          },
        },
      ],
    },
    {
      name: "load-cookies",
      description: "Load browser cookies from a JSON file.",
      options: [
        {
          name: "--file",
          description: "JSON file to load cookies from",
          isRequired: true,
          args: {
            name: "FILE",
            template: "filepaths",
          },
        },
      ],
    },
    {
      name: "highlight-click",
      description: "Highlight an element, then click it.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "is-checked",
      description: "Print whether a checkbox is checked.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "check-if-unchecked",
      description: "Check a checkbox only if it is unchecked.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "uncheck-if-checked",
      description: "Uncheck a checkbox only if it is checked.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "wait-for-element-present",
      description: "Wait until an element is present in the DOM.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--timeout",
          description: "Maximum wait time in seconds",
          args: {
            name: "TIMEOUT",
          },
        },
      ],
    },
    {
      name: "add-text",
      description: "Append text to an input or textarea.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--text",
          description: "Text to append to the element",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "send-keys",
      description: "Send keystrokes to an element.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--text",
          description: "Keys to send to the element",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "value",
      description: "Print the value of a form element.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "click-visible-elements",
      description: "Click all visible elements matching a selector.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "wait-for-and-accept-alert",
      description: "Wait for an alert that the page opens, then accept it.",
      options: [
        {
          name: "--timeout",
          description: "Maximum wait time in seconds",
          args: {
            name: "TIMEOUT",
          },
        },
      ],
    },
    {
      name: "wait-for-and-dismiss-alert",
      description: "Wait for an alert that the page opens, then dismiss it.",
      options: [
        {
          name: "--timeout",
          description: "Maximum wait time in seconds",
          args: {
            name: "TIMEOUT",
          },
        },
      ],
    },
    {
      name: "is-link-text-visible",
      description: "Print whether a link with the given text is visible.",
      options: [
        {
          name: "--text",
          description: "Exact link text to check",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "is-partial-link-text-visible",
      description: "Print whether a link containing the given text is visible.",
      options: [
        {
          name: "--text",
          description: "Link text substring to check",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "assert-link-text",
      description: "Assert a link with the given text is visible.",
      options: [
        {
          name: "--text",
          description: "Exact link text to assert",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "click-partial-link-text",
      description: "Click a link containing the given text.",
      options: [
        {
          name: "--text",
          description: "Link text substring to click",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "human-type",
      description: "Type text with human-like timing and noise.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--text",
          description: "Text to type with humanized timing",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "human-click",
      description: "Click an element with human-like timing and noise.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "smooth-scroll-to",
      description: "Smoothly scroll an element into view.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "uc-click",
      description: "Perform a UC-mode click on an element.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
      ],
    },
    {
      name: "uc-type",
      description: "Perform UC-mode typing into an element.",
      options: [
        {
          name: "--css",
          description: "CSS selector for the target element",
          isRequired: true,
          args: {
            name: "CSS",
          },
        },
        {
          name: "--text",
          description: "Text to type in UC mode",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
      ],
    },
    {
      name: "solve-captcha",
      description: "Solve the CAPTCHA on the page and check that it cleared.",
      options: [
        {
          name: "--expect-text",
          description: "Text that must be on the page afterwards (any letter case)",
          args: {
            name: "EXPECT_TEXT",
          },
        },
        {
          name: "--expect-cookie",
          description: "Cookie the browser must hold afterwards, such as cf_clearance",
          args: {
            name: "EXPECT_COOKIE",
          },
        },
        {
          name: "--wait",
          description: "Seconds to wait for the expected text",
          args: {
            name: "WAIT",
          },
        },
      ],
    },
    {
      name: ["install", "get"],
      description: "Download a driver or a browser into ./downloaded_drivers/ (Python's `sbrs get`).",
      options: [
        {
          name: ["-p", "--path"],
          description: "Also copy the driver into the folder named by SB_DRIVER_PATH_DIR (else /usr/local/bin). Never uses sudo and never replaces a symbolic link. Drivers only.",
        },
        {
          name: "--revision",
          description: "The Chromium snapshot to take (chromium only); the newest when left out.",
          args: {
            name: "REVISION",
          },
        },
        {
          name: ["--download-dir", "--dir"],
          description: "Override driver download directory.",
          args: {
            name: "DOWNLOAD_DIR",
            template: "folders",
          },
        },
        {
          name: "--install-dir",
          description: "Override driver PATH install directory (SB_DRIVER_PATH_DIR).",
          args: {
            name: "INSTALL_DIR",
            template: "folders",
          },
        },
      ],
      args: [
        {
          name: "DRIVER",
          description: "The program: chromedriver, uc_driver, geckodriver (or firefoxdriver), edgedriver (or msedgedriver), or the browsers cft, chs and chromium.",
          suggestions: ["chromedriver", "geckodriver", "edgedriver", "uc_driver", "cft", "chs", "chromium"],
        },
        {
          name: "VERSION",
          description: "A version word (stable, beta, dev, canary, latest, previous, mlatest, browser, keep), a major version, a full build, or for geckodriver a version such as 0.36.0.",
          isOptional: true,
        },
      ],
    },
    {
      name: ["drivers", "driver"],
      description: "Inspect installed browsers and WebDrivers, sync matching drivers, or clean stale downloads.",
      subcommands: [
        {
          name: ["list", "ls"],
          description: "List installed browsers, their major versions, active driver status, and downloaded drivers.",
          options: [
            {
              name: "--json",
            },
            {
              name: "--installed-only",
            },
            {
              name: ["--download-dir", "--dir"],
              description: "Override driver download directory",
              args: {
                name: "DOWNLOAD_DIR",
                template: "folders",
              },
            },
            {
              name: "--install-dir",
              description: "Override driver PATH install directory (SB_DRIVER_PATH_DIR)",
              args: {
                name: "INSTALL_DIR",
                template: "folders",
              },
            },
          ],
        },
        {
          name: "sync",
          description: "Download matching WebDriver binaries for detected browsers (or --browser).",
          options: [
            {
              name: "--dry-run",
            },
            {
              name: ["-p", "--path"],
            },
            {
              name: ["--download-dir", "--dir"],
              description: "Override driver download directory",
              args: {
                name: "DOWNLOAD_DIR",
                template: "folders",
              },
            },
            {
              name: "--install-dir",
              description: "Override driver PATH install directory (SB_DRIVER_PATH_DIR)",
              args: {
                name: "INSTALL_DIR",
                template: "folders",
              },
            },
            {
              name: "--channel",
              description: "Release channel (stable, beta, dev, canary)",
              args: {
                name: "CHANNEL",
              },
            },
          ],
        },
        {
          name: "update",
          description: "Update one or all WebDriver binaries to a specific version or release channel.",
          options: [
            {
              name: "--force",
              description: "Force re-download even if already present",
            },
            {
              name: "--version",
              description: "Target driver version",
              args: {
                name: "VERSION",
              },
            },
            {
              name: "--channel",
              description: "Release channel (stable, beta, dev, canary)",
              args: {
                name: "CHANNEL",
              },
            },
            {
              name: "--dry-run",
            },
            {
              name: ["-p", "--path"],
            },
            {
              name: ["--download-dir", "--dir"],
              args: {
                name: "DOWNLOAD_DIR",
                template: "folders",
              },
            },
            {
              name: "--install-dir",
              args: {
                name: "INSTALL_DIR",
                template: "folders",
              },
            },
          ],
          args: {
            name: "NAME",
            description: "Driver name (chromedriver, msedgedriver, geckodriver, uc_driver)",
            isOptional: true,
          },
        },
        {
          name: ["uninstall", "remove", "rm"],
          description: "Uninstall a downloaded or installed WebDriver binary by version, channel, or --all.",
          options: [
            {
              name: "--version",
              description: "Uninstall only this version",
              args: {
                name: "VERSION",
              },
            },
            {
              name: "--channel",
              description: "Uninstall only this channel (stable, beta, dev, canary)",
              args: {
                name: "CHANNEL",
              },
            },
            {
              name: "--all",
              description: "Remove all versions and PATH-installed binary",
            },
            {
              name: ["--download-dir", "--dir"],
              args: {
                name: "DOWNLOAD_DIR",
                template: "folders",
              },
            },
            {
              name: "--install-dir",
              args: {
                name: "INSTALL_DIR",
                template: "folders",
              },
            },
          ],
          args: {
            name: "NAME",
            description: "Driver name to uninstall",
          },
        },
        {
          name: "clean",
          description: "Remove stale downloaded driver versions from ./downloaded_drivers/.",
          options: [
            {
              name: "--keep",
              args: {
                name: "COUNT",
              },
            },
            {
              name: "--channel",
              description: "Clean only drivers tagged with this channel",
              args: {
                name: "CHANNEL",
              },
            },
            {
              name: "--all",
            },
            {
              name: "--dry-run",
            },
            {
              name: ["--download-dir", "--dir"],
              args: {
                name: "DOWNLOAD_DIR",
                template: "folders",
              },
            },
            {
              name: "--install-dir",
              args: {
                name: "INSTALL_DIR",
                template: "folders",
              },
            },
          ],
        },
        {
          name: "path",
          description: "Print the active installed or downloaded binary path for a driver.",
          options: [
            {
              name: ["--download-dir", "--dir"],
              args: {
                name: "DOWNLOAD_DIR",
                template: "folders",
              },
            },
            {
              name: "--install-dir",
              args: {
                name: "INSTALL_DIR",
                template: "folders",
              },
            },
          ],
          args: {
            name: "NAME",
            description: "Driver name (defaults to --browser's driver)",
            isOptional: true,
          },
        },
        {
          name: "doctor",
          description: "Check browser/driver version alignment, permissions, broken symlinks, and directories.",
          options: [
            {
              name: "--fix",
              description: "Repair missing directories, permissions, and broken symlinks",
            },
            {
              name: ["--download-dir", "--dir"],
              args: {
                name: "DOWNLOAD_DIR",
                template: "folders",
              },
            },
            {
              name: "--install-dir",
              args: {
                name: "INSTALL_DIR",
                template: "folders",
              },
            },
          ],
        },
        {
          name: "patch",
          description: "Patch a chromedriver or Chrome binary to reduce detection surface.",
          options: [
            {
              name: "--preset",
              description: "Named patch preset",
              args: {
                name: "PRESET",
                suggestions: ["balanced", "all", "aggressive", "chrome-binary"],
              },
            },
            {
              name: "--out",
              description: "Output path for patched binary",
              args: {
                name: "OUT",
                template: "filepaths",
              },
            },
            {
              name: "--in-place",
              description: "Patch target binary in place",
            },
          ],
          args: {
            name: "TARGET",
            description: "Path to chromedriver or chrome binary",
            template: "filepaths",
          },
        },
        {
          name: "launch",
          description: "Launch a driver binary or saved alias with merged flags and log capture.",
          options: [
            {
              name: "--port",
              description: "Port to pass as --port=<PORT>",
              args: {
                name: "PORT",
              },
            },
            {
              name: "--log-dir",
              description: "Override driver log directory",
              args: {
                name: "LOG_DIR",
                template: "folders",
              },
            },
            {
              name: ["--download-dir", "--dir"],
              args: {
                name: "DOWNLOAD_DIR",
                template: "folders",
              },
            },
            {
              name: "--install-dir",
              args: {
                name: "INSTALL_DIR",
                template: "folders",
              },
            },
          ],
          args: [
            {
              name: "TARGET",
              description: "Driver name, binary path, or saved alias",
            },
            {
              name: "FLAGS",
              description: "Extra flags passed to the driver",
              isOptional: true,
              isVariadic: true,
            },
          ],
        },
        {
          name: "alias",
          description: "Manage saved driver launch aliases in driver_aliases.toml.",
          subcommands: [
            {
              name: "set",
              description: "Save or update a driver launch alias.",
              options: [
                {
                  name: "--driver",
                  isRequired: true,
                  args: {
                    name: "DRIVER",
                  },
                },
                {
                  name: "--port",
                  args: {
                    name: "PORT",
                  },
                },
                {
                  name: "--env",
                  isRepeatable: true,
                  args: {
                    name: "K=V",
                  },
                },
              ],
              args: [
                {
                  name: "NAME",
                },
                {
                  name: "FLAGS",
                  isOptional: true,
                  isVariadic: true,
                },
              ],
            },
            {
              name: "list",
              description: "List saved driver aliases.",
              options: [
                {
                  name: "--json",
                },
              ],
            },
            {
              name: "show",
              description: "Show a saved driver alias as JSON.",
              args: {
                name: "NAME",
              },
            },
            {
              name: "remove",
              description: "Remove a saved driver alias.",
              args: {
                name: "NAME",
              },
            },
            {
              name: "env",
              description: "Print shell export statements for a saved alias's env vars.",
              args: {
                name: "NAME",
              },
            },
          ],
        },
        {
          name: "backup",
          description: "Create a portable .tar.gz or .zip backup of downloaded drivers and optional config/aliases.",
          options: [
            {
              name: "--include-aliases",
            },
            {
              name: "--include-config",
            },
            {
              name: ["--download-dir", "--dir"],
              args: {
                name: "DOWNLOAD_DIR",
                template: "folders",
              },
            },
          ],
          args: {
            name: "OUT",
            description: "Output .tar.gz or .zip archive path",
            template: "filepaths",
          },
        },
        {
          name: ["import", "restore"],
          description: "Restore drivers (and optional config/aliases) from a verified backup archive.",
          options: [
            {
              name: "--restore-aliases",
            },
            {
              name: "--restore-config",
            },
            {
              name: ["--download-dir", "--dir"],
              args: {
                name: "DOWNLOAD_DIR",
                template: "folders",
              },
            },
          ],
          args: {
            name: "SOURCE",
            description: "Source .tar.gz or .zip backup archive",
            template: "filepaths",
          },
        },
        {
          name: "clone",
          description: "Clone a driver binary, versioned folder, or saved alias preset.",
          options: [
            {
              name: "--patch",
              description: "Patch the cloned binary with ChromedriverPatcher",
            },
          ],
          args: [
            {
              name: "SOURCE",
            },
            {
              name: "DEST",
            },
          ],
        },
        {
          name: "config",
          description: "Inspect or modify persistent driver settings in drivers.toml.",
          subcommands: [
            {
              name: "dir",
            },
            {
              name: "path",
            },
            {
              name: "show",
              options: [
                {
                  name: "--json",
                },
              ],
            },
            {
              name: "set",
              args: [
                {
                  name: "KEY",
                },
                {
                  name: "VALUE",
                },
              ],
            },
            {
              name: "unset",
              args: {
                name: "KEY",
              },
            },
          ],
        },
        {
          name: "env",
          description: "Print effective driver environment variables (SB_DRIVERS_DIR, SB_DRIVER_PATH_DIR, etc.).",
          options: [
            {
              name: "--shell",
              description: "Shell syntax (sh, fish, powershell)",
              args: {
                name: "SHELL",
              },
            },
            {
              name: "--json",
            },
          ],
        },
        {
          name: "logs",
          description: "Inspect, tail, or clean driver launch logs.",
          subcommands: [
            {
              name: "dir",
            },
            {
              name: "path",
              args: {
                name: "DRIVER",
                isOptional: true,
              },
            },
            {
              name: "list",
              options: [
                {
                  name: "--json",
                },
              ],
            },
            {
              name: "clean",
              options: [
                {
                  name: "--keep",
                  args: {
                    name: "KEEP",
                  },
                },
                {
                  name: "--all",
                },
              ],
            },
            {
              name: "tail",
              options: [
                {
                  name: "--lines",
                  args: {
                    name: "LINES",
                  },
                },
              ],
              args: {
                name: "DRIVER",
                isOptional: true,
              },
            },
          ],
          options: [
            {
              name: "--log-dir",
              description: "Override driver log directory",
              isPersistent: true,
              args: {
                name: "LOG_DIR",
                template: "folders",
              },
            },
          ],
        },
        {
          name: "container",
          description: "Generate a reproducible Dockerfile and/or compose.yaml for multi-browser containers.",
          options: [
            {
              name: "--browsers",
              description: "Comma-separated browsers (chrome,firefox,edge,...)",
              args: {
                name: "BROWSERS",
              },
            },
            {
              name: "--mode",
              description: "Container display mode (headless or xvfb)",
              args: {
                name: "MODE",
              },
            },
            {
              name: "--format",
              description: "Output format (dockerfile, compose, or both)",
              args: {
                name: "FORMAT",
              },
            },
            {
              name: "--out",
              description: "Output directory",
              args: {
                name: "OUT",
                template: "folders",
              },
            },
            {
              name: "--base-image",
              args: {
                name: "BASE_IMAGE",
              },
            },
            {
              name: "--shm-size",
              args: {
                name: "SHM_SIZE",
              },
            },
            {
              name: "--include-aliases",
            },
            {
              name: "--driver-version",
              args: {
                name: "DRIVER_VERSION",
              },
            },
            {
              name: "--dry-run",
            },
          ],
        },
      ],
    },
    {
      name: "test",
      description: "Run the project's tests, or one example, through Cargo or cargo-nextest.",
      options: [
        {
          name: "--test",
          description: "Run one integration test file from tests/.",
          exclusiveOn: ["--example"],
          args: {
            name: "NAME",
          },
        },
        {
          name: "--example",
          description: "Run one example from examples/ instead of the tests.",
          args: {
            name: "NAME",
          },
        },
        {
          name: "--release",
          description: "Build with the release profile.",
        },
        {
          name: "--features",
          description: "Cargo features to enable, separated by commas.",
          isRepeatable: true,
          args: {
            name: "FEATURES",
          },
        },
        {
          name: "-k",
          description: "Select tests by name, as pytest's -k: `login or signup`, `not slow`, `(a or b) and not c`.",
          args: {
            name: "EXPR",
          },
        },
        {
          name: "-m",
          description: "Select tests by marker, as pytest's -m. A marker is a module name: `-m smoke` runs the tests in `mod smoke`.",
          args: {
            name: "EXPR",
          },
        },
        {
          name: ["-n", "--threads"],
          description: "How many tests run at once, as pytest-xdist's -n: a number or `auto` (SB_THREADS).",
          args: {
            name: "N|auto",
          },
        },
        {
          name: ["-s", "--no-capture"],
          description: "Show what the tests print as they run (pytest's -s).",
        },
        {
          name: "--list",
          description: "List the tests that would run and how many (`collected N items`) without running them.",
        },
        {
          name: "--watch",
          description: "Watch source and test files for changes and re-run affected tests.",
          exclusiveOn: ["--list"],
        },
        {
          name: "--all-scripts",
          description: "After the tests, run every example of the packages with `cargo run --example`.",
        },
        {
          name: "--show-report",
          description: "Open the HTML report or the dashboard in a browser window when the tests end, and wait until the window is closed.",
        },
        {
          name: "--browser",
          description: "The browser to run: chrome, edge, firefox, brave, ... (SB_BROWSER)",
          args: {
            name: "BROWSER",
            suggestions: ["chrome", "chromium", "edge", "firefox", "brave", "comet", "opera", "safari", "ie", "cft", "chs"],
          },
        },
        {
          name: "--headless",
          description: "Run without a visible window (Chrome's new headless mode) (SB_HEADLESS)",
          requiresSeparator: true,
          args: {
            name: "HEADLESS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--binary-location",
          description: "The browser binary to run (SB_CHROME_BIN)",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--proxy",
          description: "The proxy server: HOST:PORT or USER:PASS@HOST:PORT (SB_PROXY)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--user-data-dir",
          description: "The browser profile folder (SB_USER_DATA_DIR)",
          args: {
            name: "DIR",
            template: "folders",
          },
        },
        {
          name: "--extension-dir",
          description: "Unpacked extension folders to load, separated by commas (SB_EXTENSION_DIR)",
          args: {
            name: "DIR",
            template: "folders",
          },
        },
        {
          name: "--locale",
          description: "The browser locale (SB_LOCALE)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--user-agent",
          description: "The user agent string (SB_USER_AGENT)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--mode",
          description: "The driver mode: webdriver, cdp or uc (SB_MODE)",
          args: {
            name: "MODE",
            suggestions: ["webdriver", "cdp", "uc"],
          },
        },
        {
          name: "--ad-block",
          description: "Block the requests of ad and tracker hosts (SB_AD_BLOCK)",
          requiresSeparator: true,
          args: {
            name: "AD_BLOCK",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--reuse-session",
          description: "Share browsers among the tests of the run (SB_REUSE_SESSION)",
          requiresSeparator: true,
          args: {
            name: "REUSE_SESSION",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--reuse-class-session",
          description: "Share a browser among the tests of one module (SB_REUSE_CLASS_SESSION)",
          requiresSeparator: true,
          args: {
            name: "REUSE_CLASS_SESSION",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--mobile",
          description: "Emulate a mobile phone (SB_MOBILE)",
          requiresSeparator: true,
          args: {
            name: "MOBILE",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--proxy-pac-url",
          description: "A proxy auto-config URL (SB_PROXY_PAC_URL)",
          args: {
            name: "URL",
          },
        },
        {
          name: "--esc-end",
          description: "End the current test when ESC is pressed in the browser (SB_ESC_END)",
          requiresSeparator: true,
          args: {
            name: "ESC_END",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--rec-sb-cdp",
          description: "Write recordings as pure CDP code (SB_REC_SB_CDP)",
          requiresSeparator: true,
          args: {
            name: "REC_SB_CDP",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--fingerprint",
          description: "A fingerprint file every browser presents (SB_FINGERPRINT)",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--start-page",
          description: "The page every browser opens first (SB_START_PAGE)",
          args: {
            name: "URL",
          },
        },
        {
          name: "--settings-file",
          description: "The settings file to read instead of sbase_config.toml (SB_SETTINGS_FILE)",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--chrome",
          description: "Run Chrome (SB_BROWSER=chrome)",
          requiresSeparator: true,
          args: {
            name: "CHROME",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--edge",
          description: "Run Edge (SB_BROWSER=edge)",
          requiresSeparator: true,
          args: {
            name: "EDGE",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--firefox",
          description: "Run Firefox (SB_BROWSER=firefox)",
          requiresSeparator: true,
          args: {
            name: "FIREFOX",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--brave",
          description: "Run Brave (SB_BROWSER=brave)",
          requiresSeparator: true,
          args: {
            name: "BRAVE",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--comet",
          description: "Run Comet (SB_BROWSER=comet)",
          requiresSeparator: true,
          args: {
            name: "COMET",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--opera",
          description: "Run Opera (SB_BROWSER=opera)",
          requiresSeparator: true,
          args: {
            name: "OPERA",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--safari",
          description: "Run Safari (SB_BROWSER=safari)",
          requiresSeparator: true,
          args: {
            name: "SAFARI",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--ie",
          description: "Run Internet Explorer (SB_BROWSER=ie)",
          requiresSeparator: true,
          args: {
            name: "IE",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--cft",
          description: "Run Chrome for Testing (SB_BROWSER=cft)",
          requiresSeparator: true,
          args: {
            name: "CFT",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--chs",
          description: "Run chrome-headless-shell (SB_BROWSER=chs)",
          requiresSeparator: true,
          args: {
            name: "CHS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--chromium",
          description: "Run Chromium (SB_BROWSER=chromium)",
          requiresSeparator: true,
          args: {
            name: "CHROMIUM",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--headed",
          description: "Run with a visible window (SB_HEADLESS=false)",
          requiresSeparator: true,
          args: {
            name: "HEADED",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--uc",
          description: "Run in undetected-chromedriver mode (SB_MODE=uc)",
          requiresSeparator: true,
          args: {
            name: "UC",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--headless1",
          description: "Run headless with chrome-headless-shell (Chrome's old headless mode) (SB_HEADLESS1)",
          requiresSeparator: true,
          args: {
            name: "HEADLESS1",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--locale-code",
          description: "The browser language code, such as fr or ar_eg (SB_LOCALE_CODE)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--server",
          description: "The Selenium Grid server to connect to (SB_SERVER)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--port",
          description: "The port of the Selenium Grid server (SB_PORT)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--protocol",
          description: "The protocol of the Selenium Grid server: http or https (SB_PROTOCOL)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--chromium-arg",
          description: "Extra Chromium switches, separated by commas (SB_CHROMIUM_ARG)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--dark-mode",
          description: "Force Chrome's dark theme on web pages (SB_DARK_MODE)",
          requiresSeparator: true,
          args: {
            name: "DARK_MODE",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--devtools",
          description: "Open the developer tools with each tab (headed only) (SB_DEVTOOLS)",
          requiresSeparator: true,
          args: {
            name: "DEVTOOLS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--disable-features",
          description: "Chromium features to switch off, separated by commas (SB_DISABLE_FEATURES)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--disable-gpu",
          description: "Switch the GPU off (SB_DISABLE_GPU)",
          requiresSeparator: true,
          args: {
            name: "DISABLE_GPU",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--disable-ws",
          description: "Switch web security off (SB_DISABLE_WS)",
          requiresSeparator: true,
          args: {
            name: "DISABLE_WS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--guest-mode",
          description: "Open the browser as a guest (SB_GUEST_MODE)",
          requiresSeparator: true,
          args: {
            name: "GUEST_MODE",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--incognito",
          description: "Open the browser in an incognito window (SB_INCOGNITO)",
          requiresSeparator: true,
          args: {
            name: "INCOGNITO",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--host-resolver-rules",
          description: "Chromium rules that map host names to addresses (SB_HOST_RESOLVER_RULES)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--no-sandbox",
          description: "Start Chromium without its sandbox (SB_NO_SANDBOX)",
          requiresSeparator: true,
          args: {
            name: "NO_SANDBOX",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--no-tt",
          description: "Skip --test-type when launching Chromium (SB_NO_TT)",
          requiresSeparator: true,
          args: {
            name: "NO_TT",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--swiftshader",
          description: "Render with SwiftShader, a software WebGL renderer (SB_SWIFTSHADER)",
          requiresSeparator: true,
          args: {
            name: "SWIFTSHADER",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--enable-3d-apis",
          description: "Keep the GPU on in a headless session, for WebGL (SB_ENABLE_3D_APIS)",
          requiresSeparator: true,
          args: {
            name: "ENABLE_3D_APIS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--maximize",
          description: "Maximize the browser window (SB_MAXIMIZE)",
          requiresSeparator: true,
          args: {
            name: "MAXIMIZE",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--block-images",
          description: "Do not load images (SB_BLOCK_IMAGES)",
          requiresSeparator: true,
          args: {
            name: "BLOCK_IMAGES",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--disable-js",
          description: "Turn JavaScript off (SB_DISABLE_JS)",
          requiresSeparator: true,
          args: {
            name: "DISABLE_JS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--disable-cookies",
          description: "Refuse every cookie (SB_DISABLE_COOKIES)",
          requiresSeparator: true,
          args: {
            name: "DISABLE_COOKIES",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--do-not-track",
          description: "Send the DNT: 1 header (SB_DO_NOT_TRACK)",
          requiresSeparator: true,
          args: {
            name: "DO_NOT_TRACK",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--external-pdf",
          description: "Download PDF files instead of showing them (SB_EXTERNAL_PDF)",
          requiresSeparator: true,
          args: {
            name: "EXTERNAL_PDF",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--enable-sync",
          description: "Leave Chrome Sync on (SB_ENABLE_SYNC)",
          requiresSeparator: true,
          args: {
            name: "ENABLE_SYNC",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--enable-popup-blocking",
          description: "Keep popup blocking on in UC/CDP mode (SB_ENABLE_POPUP_BLOCKING)",
          requiresSeparator: true,
          args: {
            name: "ENABLE_POPUP_BLOCKING",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--disable-csp",
          description: "Strip the Content Security Policy from every response (SB_DISABLE_CSP)",
          requiresSeparator: true,
          args: {
            name: "DISABLE_CSP",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--use-auto-ext",
          description: "Keep Chrome's automation extension (SB_USE_AUTO_EXT)",
          requiresSeparator: true,
          args: {
            name: "USE_AUTO_EXT",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--proxy-driver",
          description: "Download the driver through the proxy (SB_PROXY_DRIVER)",
          requiresSeparator: true,
          args: {
            name: "PROXY_DRIVER",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--page-load-strategy",
          description: "How long a navigation waits: normal, eager or none (SB_PAGE_LOAD_STRATEGY)",
          args: {
            name: "STRATEGY",
            suggestions: ["normal", "eager", "none"],
          },
        },
        {
          name: "--window-size",
          description: "The window size: WIDTH,HEIGHT (SB_WINDOW_SIZE)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--window-position",
          description: "The window position: X,Y (SB_WINDOW_POSITION)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--device-metrics",
          description: "Emulate a phone screen: WIDTH,HEIGHT,PIXEL_RATIO (SB_DEVICE_METRICS)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--proxy-bypass-list",
          description: "Hosts that skip the proxy (SB_PROXY_BYPASS_LIST)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--proxy-preset",
          description: "Local intercepting proxy preset: burp, zap, mitmproxy, charles or proxyman (SB_PROXY_PRESET)",
          args: {
            name: "PRESET",
            suggestions: ["burp", "zap", "mitmproxy", "charles", "proxyman"],
          },
        },
        {
          name: "--ca-cert",
          description: "PEM or DER CA certificate trusted via SPKI SHA-256 pin without disabling CORS (SB_CA_CERT)",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--accept-insecure-certs",
          description: "Accept untrusted TLS certificates without disabling CORS or Same-Origin Policy (SB_ACCEPT_INSECURE_CERTS)",
          requiresSeparator: true,
          args: {
            name: "ACCEPT_INSECURE_CERTS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--driver-version",
          description: "The driver version: a number, latest, stable, beta, ... (SB_DRIVER_VERSION)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--cap-file",
          description: "A JSON file of capabilities to add to the session's (SB_CAP_FILE)",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--cap-string",
          description: "A JSON object of capabilities to add to the session's (SB_CAP_STRING)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--extension-zip",
          description: "Extension .zip or .crx files to load, separated by commas (SB_EXTENSION_ZIP)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--firefox-arg",
          description: "Firefox arguments, separated by commas (SB_FIREFOX_ARG)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--firefox-pref",
          description: "Firefox preferences, NAME:VALUE separated by commas (SB_FIREFOX_PREF)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--xvfb",
          description: "Open a virtual display for a headed browser on Linux (SB_XVFB)",
          requiresSeparator: true,
          args: {
            name: "XVFB",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--xvfb-metrics",
          description: "The virtual display size: WIDTH,HEIGHT (SB_XVFB_METRICS)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--remote-debug",
          description: "Open Chrome's remote debugger on port 9222 (SB_REMOTE_DEBUG)",
          requiresSeparator: true,
          args: {
            name: "REMOTE_DEBUG",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--log-cdp-events",
          description: "Log the DevTools Protocol events (SB_LOG_CDP_EVENTS)",
          requiresSeparator: true,
          args: {
            name: "LOG_CDP_EVENTS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--uc-cdp-events",
          description: "Log the DevTools Protocol events in undetected mode (SB_UC_CDP_EVENTS)",
          requiresSeparator: true,
          args: {
            name: "UC_CDP_EVENTS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--demo",
          description: "Highlight each element and pause after an action (SB_DEMO)",
          requiresSeparator: true,
          args: {
            name: "DEMO",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--slow",
          description: "Pause briefly after each action (SB_SLOW)",
          requiresSeparator: true,
          args: {
            name: "SLOW",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--demo-sleep",
          description: "Seconds to pause after each action in demo mode (SB_DEMO_SLEEP)",
          args: {
            name: "SECONDS",
          },
        },
        {
          name: "--message-duration",
          description: "Seconds a message stays on the page (SB_MESSAGE_DURATION)",
          args: {
            name: "SECONDS",
          },
        },
        {
          name: "--skip-js-waits",
          description: "Do not wait for the page's JavaScript to settle (SB_SKIP_JS_WAITS)",
          requiresSeparator: true,
          args: {
            name: "SKIP_JS_WAITS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--highlights",
          description: "How many times to flash a highlighted element (SB_HIGHLIGHTS)",
          args: {
            name: "COUNT",
          },
        },
        {
          name: "--interval",
          description: "Seconds between the steps of a tour or presentation (SB_INTERVAL)",
          args: {
            name: "SECONDS",
          },
        },
        {
          name: "--verify-delay",
          description: "Seconds to wait before each MasterQA verification (SB_VERIFY_DELAY)",
          args: {
            name: "SECONDS",
          },
        },
        {
          name: "--check-js",
          description: "Check each page for JavaScript errors after it opens (SB_CHECK_JS)",
          requiresSeparator: true,
          args: {
            name: "CHECK_JS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--wait-for-angularjs",
          description: "Wait for AngularJS after opening a page and clicking (SB_WAIT_FOR_ANGULARJS)",
          requiresSeparator: true,
          args: {
            name: "WAIT_FOR_ANGULARJS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--disable-beforeunload",
          description: "Remove the beforeunload prompt after each page opens (SB_DISABLE_BEFOREUNLOAD)",
          requiresSeparator: true,
          args: {
            name: "DISABLE_BEFOREUNLOAD",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--visual-baseline",
          description: "Set the visual baselines again instead of comparing (SB_VISUAL_BASELINE)",
          requiresSeparator: true,
          args: {
            name: "VISUAL_BASELINE",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--crumbs",
          description: "Delete the cookies when a reused browser is handed to the next test (SB_CRUMBS)",
          requiresSeparator: true,
          args: {
            name: "CRUMBS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--timeout-multiplier",
          description: "Multiply the default waits by this number (SB_TIMEOUT_MULTIPLIER)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--rec-sleep",
          description: "Keep the sleeps of a recording (SB_REC_SLEEP)",
          requiresSeparator: true,
          args: {
            name: "REC_SLEEP",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--env",
          description: "The environment the tests run against: qa, staging, production, ... (SB_ENV)",
          args: {
            name: "ENV",
            suggestions: ["qa", "rc", "staging", "develop", "production", "performance", "replica", "fedramp", "offline", "online", "master", "remote", "legacy", "local", "alpha", "beta", "demo", "gdpr", "main", "test", "gov", "new", "old", "uat"],
          },
        },
        {
          name: "--account",
          description: "A free account name for the tests (SB_ACCOUNT)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--data",
          description: "Free test data (SB_DATA)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--var1",
          description: "A free variable for the tests (SB_VAR1)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--var2",
          description: "A free variable for the tests (SB_VAR2)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--var3",
          description: "A free variable for the tests (SB_VAR3)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--variables",
          description: "A dictionary of values: JSON or a Python dictionary literal (SB_VARIABLES)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--sbdb",
          description: "Stop in an sbdb post-mortem prompt when a test fails (SB_SBDB)",
          requiresSeparator: true,
          args: {
            name: "SBDB",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--debug-on-start",
          description: "Stop in an sbdb prompt before each test's body (SB_DEBUG_ON_START)",
          requiresSeparator: true,
          args: {
            name: "DEBUG_ON_START",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--debug-on-exit",
          description: "Stop in an sbdb prompt after each test, before the browser quits (SB_DEBUG_ON_EXIT)",
          requiresSeparator: true,
          args: {
            name: "DEBUG_ON_EXIT",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--reruns",
          description: "Run a failing test again this many times (SB_RERUNS)",
          args: {
            name: "COUNT",
          },
        },
        {
          name: "--reruns-delay",
          description: "Seconds to wait between reruns (SB_RERUNS_DELAY)",
          args: {
            name: "SECONDS",
          },
        },
        {
          name: "--time-limit",
          description: "Fail a test that runs longer than this many seconds (SB_TIME_LIMIT)",
          args: {
            name: "SECONDS",
          },
        },
        {
          name: "--runner",
          description: "The test runner: cargo or nextest (SB_TEST_RUNNER)",
          args: {
            name: "RUNNER",
            suggestions: ["cargo", "nextest"],
          },
        },
        {
          name: "--screenshot",
          description: "Save a screenshot of passing tests too (SB_SAVE_SCREENSHOT)",
          requiresSeparator: true,
          args: {
            name: "SCREENSHOT",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--no-screenshot",
          description: "Save no screenshot of failing tests (SB_NO_SCREENSHOT)",
          requiresSeparator: true,
          args: {
            name: "NO_SCREENSHOT",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--list-fail-page",
          description: "Print the URL of the page a failing test ended on (SB_LIST_FAIL_PAGE)",
          requiresSeparator: true,
          args: {
            name: "LIST_FAIL_PAGE",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--archive-logs",
          description: "Keep the old latest_logs folder in archived_logs (SB_ARCHIVE_LOGS)",
          requiresSeparator: true,
          args: {
            name: "ARCHIVE_LOGS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--archive-downloads",
          description: "Keep the old downloaded_files folder in archived_files (SB_ARCHIVE_DOWNLOADS)",
          requiresSeparator: true,
          args: {
            name: "ARCHIVE_DOWNLOADS",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--dashboard",
          description: "Write the results dashboard (SB_DASHBOARD)",
          requiresSeparator: true,
          args: {
            name: "DASHBOARD",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--dash-title",
          description: "The dashboard's title (SB_DASH_TITLE)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--html",
          description: "Write an HTML report to this file (SB_HTML)",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--junit-xml",
          description: "Write a JUnit XML report to this file (SB_JUNIT_XML)",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--alluredir",
          description: "Write Allure results to this folder (SB_ALLURE_DIR)",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--with-db-reporting",
          description: "Record each test's outcome in the results database (SB_WITH_DB_REPORTING)",
          requiresSeparator: true,
          args: {
            name: "WITH_DB_REPORTING",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--database-env",
          description: "Which results database to use (SB_DATABASE_ENV)",
          args: {
            name: "VALUE",
          },
        },
        {
          name: "--with-s3-logging",
          description: "Upload each test's logs to S3 (SB_WITH_S3_LOGGING)",
          requiresSeparator: true,
          args: {
            name: "WITH_S3_LOGGING",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--rec",
          description: "Record the browser actions as a test (SB_RECORDER)",
          requiresSeparator: true,
          args: {
            name: "REC",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--rec-gherkin",
          description: "Also write the recording as a Gherkin feature (SB_REC_GHERKIN)",
          requiresSeparator: true,
          args: {
            name: "REC_GHERKIN",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--rec-print",
          description: "Print the recording when the test ends (SB_REC_PRINT)",
          requiresSeparator: true,
          args: {
            name: "REC_PRINT",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
        {
          name: "--rec-script",
          description: "Write the recording as a script (SB_REC_SCRIPT)",
          requiresSeparator: true,
          args: {
            name: "REC_SCRIPT",
            isOptional: true,
            suggestions: ["true", "false"],
          },
        },
      ],
      args: [
        {
          name: "FILTER",
          description: "Run only the tests whose name contains this text.",
          isOptional: true,
        },
        {
          name: "HARNESS_ARGS",
          description: "Arguments for the test harness, after `--` (for example --exact).",
          isOptional: true,
          isVariadic: true,
        },
      ],
    },
    {
      name: "bdd-options",
      description: "Print how Python SeleniumBase's behave options map to `sbrs test`.",
    },
    {
      name: "options",
      description: "List the browser options: each flag, its `SB_*` variable and its key in the settings file.",
      options: [
        {
          name: "--markdown",
          description: "Print a Markdown table, for the documentation.",
        },
        {
          name: "--all",
          description: "Also list the options of the test run (`sbrs test`).",
        },
        {
          name: "--env",
          description: "List the environment variables `sbrs` and `sbrs-mcp` read instead of the options.",
        },
      ],
    },
    {
      name: "methods",
      description: "List the common methods of the test API, as they are called on `sb`.",
    },
    {
      name: ["grid-hub", "grid_hub"],
      description: "Start, stop, restart or check a Selenium Grid hub.",
      options: [
        {
          name: "--jar",
          description: "The Selenium Server jar (default: SB_SELENIUM_SERVER_JAR, else the newest in downloaded_drivers/). This command never downloads it.",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--java",
          description: "The Java executable (default: `java` on PATH).",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--grid-host",
          description: "The address to listen on.",
          args: {
            name: "HOST",
          },
        },
        {
          name: "--grid-port",
          description: "The port to listen on (default: 4444 for a hub, 5555 for a node).",
          args: {
            name: "PORT",
          },
        },
        {
          name: "--hub",
          description: "For a node, the hub to register with: a host or a URL.",
          args: {
            name: "HOST_OR_URL",
          },
        },
        {
          name: "--timeout",
          description: "Close sessions that have been idle this many seconds.",
          args: {
            name: "SECONDS",
          },
        },
        {
          name: "--wait",
          description: "How many seconds `start` waits for the Grid to become ready.",
          args: {
            name: "SECONDS",
          },
        },
        {
          name: ["-v", "--verbose"],
          description: "Log at INFO instead of WARNING.",
        },
        {
          name: "--skip-port-check",
          description: "Start even if something already accepts connections on the port.",
        },
      ],
      args: [
        {
          name: "ACTION",
          description: "What to do with the Grid process.",
          suggestions: ["start", "stop", "restart", "status"],
        },
        {
          name: "EXTRA_ARGS",
          description: "More arguments for the Selenium Server, after `--`.",
          isOptional: true,
          isVariadic: true,
        },
      ],
    },
    {
      name: ["grid-node", "grid_node"],
      description: "Start, stop, restart or check a Selenium Grid node.",
      options: [
        {
          name: "--jar",
          description: "The Selenium Server jar (default: SB_SELENIUM_SERVER_JAR, else the newest in downloaded_drivers/). This command never downloads it.",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--java",
          description: "The Java executable (default: `java` on PATH).",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--grid-host",
          description: "The address to listen on.",
          args: {
            name: "HOST",
          },
        },
        {
          name: "--grid-port",
          description: "The port to listen on (default: 4444 for a hub, 5555 for a node).",
          args: {
            name: "PORT",
          },
        },
        {
          name: "--hub",
          description: "For a node, the hub to register with: a host or a URL.",
          args: {
            name: "HOST_OR_URL",
          },
        },
        {
          name: "--timeout",
          description: "Close sessions that have been idle this many seconds.",
          args: {
            name: "SECONDS",
          },
        },
        {
          name: "--wait",
          description: "How many seconds `start` waits for the Grid to become ready.",
          args: {
            name: "SECONDS",
          },
        },
        {
          name: ["-v", "--verbose"],
          description: "Log at INFO instead of WARNING.",
        },
        {
          name: "--skip-port-check",
          description: "Start even if something already accepts connections on the port.",
        },
      ],
      args: [
        {
          name: "ACTION",
          description: "What to do with the Grid process.",
          suggestions: ["start", "stop", "restart", "status"],
        },
        {
          name: "EXTRA_ARGS",
          description: "More arguments for the Selenium Server, after `--`.",
          isOptional: true,
          isVariadic: true,
        },
      ],
    },
    {
      name: "translate",
      description: "Write the actions of a JSON scenario in another language.",
      options: [
        {
          name: "--en",
          description: "English strings",
        },
        {
          name: "--zh",
          description: "Chinese strings",
        },
        {
          name: "--nl",
          description: "Dutch strings",
        },
        {
          name: "--fr",
          description: "French strings",
        },
        {
          name: "--it",
          description: "Italian strings",
        },
        {
          name: "--ja",
          description: "Japanese strings",
        },
        {
          name: "--ko",
          description: "Korean strings",
        },
        {
          name: "--pt",
          description: "Portuguese strings",
        },
        {
          name: "--ru",
          description: "Russian strings",
        },
        {
          name: "--es",
          description: "Spanish strings",
        },
        {
          name: ["-p", "--print"],
          description: "Print the translation (the default when no other action is given). With -o or -c it is printed as well as written.",
        },
        {
          name: ["-o", "--overwrite"],
          description: "Replace the file with the translation.",
          exclusiveOn: ["--copy"],
        },
        {
          name: ["-c", "--copy"],
          description: "Write the translation to a new file next to it, such as `login_es.json`.",
        },
        {
          name: ["-n", "--line-numbers"],
          description: "Put the line number in front of every printed line.",
        },
      ],
      args: {
        name: "FILE",
        description: "The scenario file.",
        template: "filepaths",
      },
    },
    {
      name: "mkdir",
      description: "Create a folder with a runnable browser-test suite.",
      options: [
        {
          name: ["-b", "--basic"],
          description: "Create only the scaffolding, with no example tests.",
        },
        {
          name: "--gha",
          description: "Also write a GitHub Actions workflow, .github/workflows/sbrs-tests.yml, here.",
        },
        {
          name: "--bdd",
          description: "Also write a Gherkin scenario that runs on the built-in steps (needs the bdd feature).",
        },
        {
          name: "--force",
          description: "Replace generated files that already exist.",
        },
      ],
      args: {
        name: "DIR",
        description: "Folder to create, for example `tests/ui`.",
        template: "folders",
      },
    },
    {
      name: ["mkfile", "new"],
      description: "Create a browser-test file.",
      options: [
        {
          name: "--url",
          description: "Page the test opens (default: https://example.com). A bare host such as wikipedia.org gets https://; the test is then the basic one.",
          args: {
            name: "URL",
          },
        },
        {
          name: ["-b", "--basic"],
          description: "Leave the test body empty: it only opens the page.",
        },
        {
          name: ["-r", "--rec"],
          description: "Add a recorder breakpoint for Recorder Mode (also --record, --recorder).",
        },
        {
          name: "--uc",
          description: "UC Mode: the run_browser_test closure with the UC driver, a basic body and English.",
        },
        {
          name: "--cdp",
          description: "Pure CDP: the sb_cdp fixture, a basic body and English.",
        },
        {
          name: "--force",
          description: "Replace the file if it already exists.",
        },
        {
          name: "--en",
          description: "English strings",
        },
        {
          name: "--zh",
          description: "Chinese strings",
        },
        {
          name: "--nl",
          description: "Dutch strings",
        },
        {
          name: "--fr",
          description: "French strings",
        },
        {
          name: "--it",
          description: "Italian strings",
        },
        {
          name: "--ja",
          description: "Japanese strings",
        },
        {
          name: "--ko",
          description: "Korean strings",
        },
        {
          name: "--pt",
          description: "Portuguese strings",
        },
        {
          name: "--ru",
          description: "Russian strings",
        },
        {
          name: "--es",
          description: "Spanish strings",
        },
        {
          name: "--pf",
          description: "The rstest `sb` fixture (the default)",
        },
        {
          name: "--bc",
          description: "The BaseCase made and quit by hand",
        },
        {
          name: "--cm",
          description: "A closure run by run_browser_test",
        },
        {
          name: "--dc",
          description: "The pure CDP `sb_cdp` fixture",
        },
        {
          name: "--dm",
          description: "A pure CDP browser launched and closed by hand",
        },
        {
          name: "--cf",
          description: "Not ported: class fixtures have no Rust form (use --pf)",
        },
      ],
      args: {
        name: "FILE",
        description: "File to create, for example `tests/login.rs`.",
        template: "filepaths",
      },
    },
    {
      name: ["commander", "gui"],
      description: "Launch the Commander, a terminal app (needs a build with the `tui` feature).",
      options: [
        {
          name: "-k",
          description: "Start with the list narrowed to the names that contain FILTER.",
          args: {
            name: "FILTER",
          },
        },
      ],
      args: {
        name: "PATH",
        description: "A project folder, a folder of test files, or one test file.",
        isOptional: true,
        template: "filepaths",
      },
    },
    {
      name: ["caseplans", "case-plans", "case_plans"],
      description: "Launch the Case Plans Generator, a terminal app (needs a build with the `tui` feature).",
      options: [
        {
          name: "-k",
          description: "Start with the list narrowed to the tests whose id contains FILTER.",
          exclusiveOn: ["--starter"],
          args: {
            name: "FILTER",
          },
        },
        {
          name: "--starter",
          description: "Write the starter checklist `CASE_PLANS.md` instead; this needs no `tui` feature.",
        },
      ],
      args: {
        name: "PATH",
        description: "A folder of tests, or one test file.",
        isOptional: true,
        template: "filepaths",
      },
    },
    {
      name: "bdd",
      description: "Launch the Behave Commander, a terminal app (needs a build with the `tui` feature).",
      options: [
        {
          name: "--new",
          description: "Prompt for a name, a title and scenarios and write a new feature file instead; this needs no `tui` feature.",
        },
      ],
      args: {
        name: "PATH",
        description: "A folder of feature files, or one `.feature` file.",
        isOptional: true,
        template: "filepaths",
      },
    },
    {
      name: "print",
      description: "Print a file, with a line number in front of every line if you ask for it.",
      options: [
        {
          name: ["-n", "--line-numbers"],
          description: "Put the line number in front of every line.",
        },
      ],
      args: {
        name: "FILE",
        description: "File to print.",
        template: "filepaths",
      },
    },
    {
      name: ["extract-objects", "extract_objects"],
      description: "Move the selectors of a Rust test into page objects in `page_objects.rs`.",
      args: {
        name: "FILE",
        description: "The Rust test file whose selectors become page objects.",
        template: "filepaths",
      },
    },
    {
      name: ["inject-objects", "inject_objects"],
      description: "Replace the selectors of a Rust test with the page objects of `page_objects.rs`.",
      options: [
        {
          name: ["-c", "--comments"],
          description: "Add the selector as a comment, such as `// \"#user\"`, at the end of each line it replaced.",
        },
      ],
      args: {
        name: "FILE",
        description: "The Rust test file whose selectors are replaced by page objects.",
        template: "filepaths",
      },
    },
    {
      name: ["revert-objects", "revert_objects"],
      description: "Put the selectors back where a Rust test uses page objects.",
      options: [
        {
          name: ["-c", "--comments"],
          description: "Also take off the comments that `inject-objects -c` appended to the lines it changed.",
        },
      ],
      args: {
        name: "FILE",
        description: "The Rust test file whose page objects are replaced by their selectors.",
        template: "filepaths",
      },
    },
    {
      name: "objectify",
      description: "Turn the selectors of a Rust test into page objects: extract-objects, then inject-objects.",
      options: [
        {
          name: ["-c", "--comments"],
          description: "Add the selector as a comment, such as `// \"#user\"`, at the end of each line it replaced.",
        },
      ],
      args: {
        name: "FILE",
        description: "The Rust test file whose selectors are replaced by page objects.",
        template: "filepaths",
      },
    },
    {
      name: "mkpres",
      description: "Create a test that builds a slide deck.",
      options: [
        {
          name: "--force",
          description: "Replace the file if it already exists.",
        },
        {
          name: "--en",
          description: "English strings",
        },
        {
          name: "--zh",
          description: "Chinese strings",
        },
        {
          name: "--nl",
          description: "Dutch strings",
        },
        {
          name: "--fr",
          description: "French strings",
        },
        {
          name: "--it",
          description: "Italian strings",
        },
        {
          name: "--ja",
          description: "Japanese strings",
        },
        {
          name: "--ko",
          description: "Korean strings",
        },
        {
          name: "--pt",
          description: "Portuguese strings",
        },
        {
          name: "--ru",
          description: "Russian strings",
        },
        {
          name: "--es",
          description: "Spanish strings",
        },
      ],
      args: {
        name: "FILE",
        description: "File to create, for example `tests/deck.rs`.",
        template: "filepaths",
      },
    },
    {
      name: "mkchart",
      description: "Create a test that shows a chart on a slide.",
      options: [
        {
          name: "--force",
          description: "Replace the file if it already exists.",
        },
        {
          name: "--en",
          description: "English strings",
        },
        {
          name: "--zh",
          description: "Chinese strings",
        },
        {
          name: "--nl",
          description: "Dutch strings",
        },
        {
          name: "--fr",
          description: "French strings",
        },
        {
          name: "--it",
          description: "Italian strings",
        },
        {
          name: "--ja",
          description: "Japanese strings",
        },
        {
          name: "--ko",
          description: "Korean strings",
        },
        {
          name: "--pt",
          description: "Portuguese strings",
        },
        {
          name: "--ru",
          description: "Russian strings",
        },
        {
          name: "--es",
          description: "Spanish strings",
        },
      ],
      args: {
        name: "FILE",
        description: "File to create, for example `tests/chart.rs`.",
        template: "filepaths",
      },
    },
    {
      name: "convert",
      description: "Convert an exported Selenium WebDriver test (Python) into a Rust test.",
      options: [
        {
          name: "--force",
          description: "Replace the converted file if it already exists.",
        },
        {
          name: ["-p", "--print"],
          description: "Print the converted Rust file to standard output (syntax-highlighted on a terminal).",
        },
      ],
      args: {
        name: "FILE",
        description: "The exported Selenium WebDriver test (a Selenium IDE or Katalon Recorder export).",
        template: "filepaths",
      },
    },
    {
      name: ["mkrec", "codegen", "record"],
      description: "Create a new test file with the Recorder: record your actions in a browser, then save them as a test.",
      options: [
        {
          name: "--overwrite",
          description: "Overwrite the file when it exists",
        },
        {
          name: "--gherkin",
          description: "Also write the recording as a Gherkin feature (same as --rec-gherkin)",
        },
      ],
      args: {
        name: "FILE",
        description: "The test file to create (FILE.rs)",
        template: "filepaths",
      },
    },
    {
      name: "recorder",
      description: "Launch the Recorder, a terminal app (needs a build with the `tui` feature).",
    },
    {
      name: "run-scenario",
      description: "Run a scenario file, the way to do several steps in one browser, and write an optional dashboard.",
      options: [
        {
          name: "--file",
          description: "Scenario file to run",
          isRequired: true,
          args: {
            name: "FILE",
            template: "filepaths",
          },
        },
        {
          name: "--dashboard",
          description: "Optional path to write a scenario dashboard",
          args: {
            name: "DASHBOARD",
            template: "filepaths",
          },
        },
      ],
    },
    {
      name: "completions",
      description: "Generate or install a completion script for a supported shell or IDE terminal (`warp`, `inshellisense`, `carapace`, `nushell`, `fig`).",
      options: [
        {
          name: "--install",
          description: "Install the generated artifact into the standard user location for the target",
        },
      ],
      args: {
        name: "SHELL",
        description: "Shell or IDE target (`bash`, `zsh`, `fish`, `elvish`, `powershell`, `warp`, `inshellisense`, `inshellisense-json`, `carapace`, `nushell`, `warp-workflows`, `fig`, `usage`, `man`)",
        suggestions: ["bash", "zsh", "fish", "elvish", "powershell", "warp", "inshellisense", "inshellisense-json", "carapace", "nushell", "nu", "warp-workflows", "fig", "mcp-schema", "mcp-rmcp", "mcp-rust-sdk", "usage", "man"],
      },
    },
    {
      name: "import-python",
      description: "Convert common SeleniumBase or Selenium Python code into a Rust test.",
      options: [
        {
          name: ["-o", "--output"],
          description: "Output file for the generated Rust test",
          args: {
            name: "OUTPUT",
            template: "filepaths",
          },
        },
        {
          name: "--source",
          description: "Source API to assume when converting Python code",
          args: {
            name: "SOURCE",
            suggestions: ["auto", "selenium-base", "selenium"],
          },
        },
        {
          name: "--test-name",
          description: "Name of the generated test function",
          args: {
            name: "TEST_NAME",
          },
        },
      ],
      args: {
        name: "FILE",
        description: "Python source file to convert.",
        template: "filepaths",
      },
    },
    {
      name: ["import-playwright", "import-pw"],
      description: "Convert Playwright tests or a script (JavaScript, TypeScript or Python) into Rust tests for the pure CDP engine.",
      options: [
        {
          name: ["-o", "--output"],
          description: "Output file for the generated Rust tests",
          args: {
            name: "OUTPUT",
            template: "filepaths",
          },
        },
        {
          name: "--language",
          description: "Source language (default: from the file extension, else from the content)",
          args: {
            name: "LANGUAGE",
            suggestions: ["js", "ts", "python"],
          },
        },
        {
          name: "--test-name",
          description: "Name of the test generated for a script without test titles (default: the file name)",
          args: {
            name: "TEST_NAME",
          },
        },
      ],
      args: {
        name: "FILE",
        description: "Playwright source file to convert.",
        template: "filepaths",
      },
    },
    {
      name: ["import-puppeteer", "import-pptr"],
      description: "Convert Puppeteer scripts or tests (JavaScript, TypeScript) or a Chrome Recorder JSON export into Rust tests for the pure CDP engine.",
      options: [
        {
          name: ["-o", "--output"],
          description: "Output file for the generated Rust tests",
          args: {
            name: "OUTPUT",
            template: "filepaths",
          },
        },
        {
          name: "--language",
          description: "Source language (default: from the file extension, else from the content)",
          args: {
            name: "LANGUAGE",
            suggestions: ["js", "ts", "json"],
          },
        },
        {
          name: "--test-name",
          description: "Name of the test generated for a script without test titles (default: the file name)",
          args: {
            name: "TEST_NAME",
          },
        },
      ],
      args: {
        name: "FILE",
        description: "Puppeteer source file (or Recorder `.json` export) to convert.",
        template: "filepaths",
      },
    },
    {
      name: "download-file",
      description: "Download a file from a URL (browser download with an HTTP fallback).",
      options: [
        {
          name: ["-o", "--output"],
          description: "Output file path (defaults to the URL file name in the current directory)",
          args: {
            name: "OUTPUT",
            template: "filepaths",
          },
        },
        {
          name: "--timeout",
          description: "Seconds to wait for the browser download before falling back to HTTP",
          args: {
            name: "TIMEOUT",
          },
        },
      ],
      args: {
        name: "URL",
        description: "URL of the file to download",
      },
    },
    {
      name: "print-pdf",
      description: "Print a page to PDF and save it to disk.",
      options: [
        {
          name: ["-o", "--output"],
          description: "Output PDF file path",
          args: {
            name: "OUTPUT",
            template: "filepaths",
          },
        },
      ],
      args: {
        name: "URL",
        description: "URL to render as a PDF",
      },
    },
    {
      name: "pdf-text",
      description: "Print the text extracted from a page or PDF URL.",
      options: [
        {
          name: "--save-pdf",
          description: "Also keep the intermediate PDF at this path",
          args: {
            name: "SAVE_PDF",
            template: "filepaths",
          },
        },
      ],
      args: {
        name: "URL",
        description: "URL of the page or PDF to extract text from",
      },
    },
    {
      name: "assert-pdf-text",
      description: "Assert that a page or PDF URL contains the expected text.",
      options: [
        {
          name: "--text",
          description: "Text that must appear in the PDF",
          isRequired: true,
          args: {
            name: "TEXT",
          },
        },
        {
          name: "--save-pdf",
          description: "Also keep the intermediate PDF at this path",
          args: {
            name: "SAVE_PDF",
            template: "filepaths",
          },
        },
      ],
      args: {
        name: "URL",
        description: "URL of the page or PDF to check",
      },
    },
    {
      name: "choose-file",
      description: "Upload a local file into a file input.",
      args: [
        {
          name: "SELECTOR",
          description: "CSS selector of the <input type=file> element",
        },
        {
          name: "FILE",
          description: "Local file to upload",
          template: "filepaths",
        },
      ],
    },
    {
      name: "deferred",
      description: "Run several assertions, then report every failure at once.",
      options: [
        {
          name: "--assert",
          description: "Assertion spec: element=<css>, text=<css>:<text>, title=<text>, or url=<text>",
          isRepeatable: true,
          args: {
            name: "SPEC",
          },
        },
        {
          name: "--spec",
          description: "JSON file containing an array of assertion specs",
          args: {
            name: "SPEC",
            template: "filepaths",
          },
        },
      ],
    },
    {
      name: "replay",
      description: "Replay a recorded action file (recordings/NAME_rec.json) against a fresh browser.",
      args: {
        name: "FILE",
        description: "JSON or YAML action file (recordings/NAME_rec.json)",
        template: "filepaths",
      },
    },
    {
      name: "devtools",
      description: "Launch Chrome with an open DevTools endpoint and print MCP client configs.",
      options: [
        {
          name: "--port",
          description: "DevTools port on 127.0.0.1 (0 lets Chrome pick a free one)",
          args: {
            name: "PORT",
          },
        },
        {
          name: "--browser-path",
          description: "Browser binary to launch, such as Microsoft Edge or another Chromium browser",
          args: {
            name: "PATH",
            template: "filepaths",
          },
        },
        {
          name: "--json",
          description: "Print the endpoint and configs as one line of JSON instead of text",
        },
      ],
    },
    {
      name: "plugin",
      description: "List the built-in plugins, or show what one declares.",
      subcommands: [
        {
          name: ["list", "ls"],
          description: "List the built-in and installed plugins, and whether they are enabled.",
        },
        {
          name: "info",
          description: "Show what one plugin declares and what it may do.",
          args: {
            name: "NAME",
            description: "The plugin's name, as `sbrs plugin list` shows it.",
          },
        },
        {
          name: "run",
          description: "Run the task of a plugin on a browser it starts, and write its results as JSON lines.",
          options: [
            {
              name: "--input",
              description: "A JSON file with the task's input, or `-` to read it from standard input.",
              args: {
                name: "FILE",
                template: "filepaths",
              },
            },
            {
              name: "--out",
              description: "Write the results to this file, one JSON value per line (default: standard output).",
              args: {
                name: "FILE",
                template: "filepaths",
              },
            },
          ],
          args: {
            name: "NAME",
            description: "The plugin whose task to run, as `sbrs plugin list` shows it.",
          },
        },
        {
          name: ["install", "add"],
          description: "Install a plugin from a local directory, git URL, GitHub `owner/repo`, or catalog name.",
          options: [
            {
              name: "--name",
              description: "Override the installed plugin name.",
              args: {
                name: "NAME",
              },
            },
            {
              name: "--force",
              description: "Reinstall even when the plugin already exists in the store.",
            },
          ],
          args: {
            name: "SOURCE",
            description: "Local directory, git URL, `owner/repo`, or community catalog name.",
            template: "filepaths",
          },
        },
        {
          name: ["uninstall", "remove", "rm"],
          description: "Uninstall an installed plugin from the user plugin directory.",
          args: {
            name: "NAME",
            description: "Plugin name.",
          },
        },
        {
          name: ["upgrade", "update"],
          description: "Upgrade one installed plugin, or all installed plugins when NAME is omitted.",
          args: {
            name: "NAME",
            description: "Specific plugin to upgrade (upgrades all installed plugins when omitted).",
            isOptional: true,
          },
        },
        {
          name: "search",
          description: "Search built-in, community catalog, and installed plugins.",
          args: {
            name: "QUERY",
            description: "Search term matching name, category, or summary (lists all when omitted).",
            isOptional: true,
          },
        },
        {
          name: "enable",
          description: "Enable a plugin in the user plugin store.",
          args: {
            name: "NAME",
            description: "Plugin name.",
          },
        },
        {
          name: "disable",
          description: "Disable a plugin in the user plugin store.",
          args: {
            name: "NAME",
            description: "Plugin name.",
          },
        },
        {
          name: ["directory", "dir"],
          description: "Print (and optionally initialize) the user plugins directory.",
          options: [
            {
              name: "--ensure",
              description: "Create the plugins directory and registry file if they do not exist.",
            },
          ],
        },
        {
          name: "verify",
          description: "Verify installed plugins and active plugin configuration integrity.",
          options: [
            {
              name: "--json",
              description: "Emit machine-readable JSON instead of text.",
            },
          ],
          args: {
            name: "NAME",
            description: "Specific plugin name to verify (verifies all when omitted).",
            isOptional: true,
          },
        },
        {
          name: "sync",
          description: "Synchronize the user plugin registry with installed directories and origins.",
          options: [
            {
              name: "--prune",
              description: "Remove broken registry entries and untracked folders in the store.",
            },
            {
              name: "--json",
              description: "Emit machine-readable JSON instead of text.",
            },
          ],
          args: {
            name: "NAME",
            description: "Specific installed plugin to synchronize (synchronizes all when omitted).",
            isOptional: true,
          },
        },
        {
          name: "audit",
          description: "Audit capabilities, risk tiers, seals, and trust origins of plugins.",
          options: [
            {
              name: "--all",
              description: "Audit every built-in plugin even when specific plugins are enabled.",
            },
            {
              name: "--json",
              description: "Emit machine-readable JSON instead of text.",
            },
          ],
          args: {
            name: "NAME",
            description: "Specific built-in plugin to audit.",
            isOptional: true,
          },
        },
      ],
    },
    {
      name: "trace",
      description: "Look at a recorded trace.",
      subcommands: [
        {
          name: "show",
          description: "Open the viewer of a trace folder in the system's default browser.",
          options: [
            {
              name: "--print",
              description: "Print the viewer's path instead of opening it.",
            },
          ],
          args: {
            name: "FOLDER",
            description: "The trace folder, or its index.html.",
            template: "folders",
          },
        },
      ],
    },
    {
      name: "har",
      description: "Convert recorded HAR 1.2 archives to Burp XML, Postman v2.1, cURL, or Netscape cookies.",
      subcommands: [
        {
          name: "convert",
          description: "Convert a recorded HAR 1.2 file into Burp Suite XML, Postman v2.1, cURL, or Netscape cookies.",
          options: [
            {
              name: "--from",
              description: "Input HAR 1.2 JSON file to convert.",
              isRequired: true,
              args: {
                name: "HAR",
                template: "filepaths",
              },
            },
            {
              name: "--format",
              description: "Target export format (har, burp-xml, postman, curl, cookies).",
              isRequired: true,
              args: {
                name: "FORMAT",
                suggestions: ["har", "burp-xml", "postman", "curl", "cookies"],
              },
            },
            {
              name: ["-o", "--out"],
              description: "Destination file path; omit to print to stdout.",
              args: {
                name: "PATH",
                template: "filepaths",
              },
            },
            {
              name: "--name",
              description: "Collection name used when exporting Postman Collection v2.1 JSON.",
              args: {
                name: "NAME",
              },
            },
          ],
        },
      ],
    },
    {
      name: "session",
      description: "Manage persistent named Pure CDP browser sessions (`open`, `list`, `snapshot`, `click`, `fill`, `eval`, `close`).",
      subcommands: [
        {
          name: "open",
          description: "Launch or attach a persistent named browser session and navigate to URL.",
          options: [
            {
              name: "--name",
              description: "Session name in the local registry (default: `default`).",
              args: {
                name: "NAME",
              },
            },
            {
              name: "--port",
              description: "DevTools debugging port on 127.0.0.1 (0 or omitted picks a free port; an active DevTools port is attached).",
              args: {
                name: "PORT",
              },
            },
            {
              name: "--json",
              description: "Print the registered session metadata as JSON.",
            },
          ],
          args: {
            name: "URL",
            description: "URL or local file path to open in the session.",
          },
        },
        {
          name: "list",
          description: "List registered browser sessions and check whether each endpoint is reachable.",
          options: [
            {
              name: "--json",
              description: "Print the session list and liveness status as JSON.",
            },
            {
              name: "--prune",
              description: "Remove unreachable sessions from the registry.",
            },
          ],
        },
        {
          name: "snapshot",
          description: "Print an accessibility and interactive-element snapshot with stable refs (`e1`, `e2`, ...).",
          options: [
            {
              name: "--name",
              description: "Registered session name (default: the active default session).",
              args: {
                name: "NAME",
              },
            },
            {
              name: "--find",
              description: "Case-insensitive substring filter applied across role, name, tag, selector, and link target.",
              args: {
                name: "TEXT",
              },
            },
            {
              name: "--full",
              description: "Include non-interactive landmarks, headings, and text elements in addition to controls.",
            },
            {
              name: "--json",
              description: "Print the snapshot as structured JSON.",
            },
          ],
        },
        {
          name: "click",
          description: "Click an element (CSS/XPath/link selector or snapshot ref like `e1` / `@e1`) in a session.",
          options: [
            {
              name: "--name",
              description: "Registered session name (default: the active default session).",
              args: {
                name: "NAME",
              },
            },
          ],
          args: {
            name: "SELECTOR",
            description: "CSS/XPath/link selector or snapshot ref (`e1`, `@e1`) to click.",
          },
        },
        {
          name: "fill",
          description: "Fill an input or textarea in a session with VALUE.",
          options: [
            {
              name: "--name",
              description: "Registered session name (default: the active default session).",
              args: {
                name: "NAME",
              },
            },
          ],
          args: [
            {
              name: "SELECTOR",
              description: "CSS/XPath/link selector or snapshot ref (`e1`, `@e1`) of the input or textarea.",
            },
            {
              name: "VALUE",
              description: "Text value to fill into the element.",
            },
          ],
        },
        {
          name: "eval",
          description: "Evaluate a JavaScript expression in a session and print the result.",
          options: [
            {
              name: "--name",
              description: "Registered session name (default: the active default session).",
              args: {
                name: "NAME",
              },
            },
            {
              name: "--json",
              description: "Print the evaluated value as JSON.",
            },
          ],
          args: {
            name: "EXPR",
            description: "JavaScript expression to evaluate in the active page.",
          },
        },
        {
          name: "close",
          description: "Close (or detach from) one or all registered browser sessions.",
          options: [
            {
              name: "--name",
              description: "Registered session name to close (default: the active default session).",
              exclusiveOn: ["--all"],
              args: {
                name: "NAME",
              },
            },
            {
              name: "--all",
              description: "Close or detach every registered session.",
            },
            {
              name: "--detach",
              description: "Remove the session from the registry without shutting down the browser process.",
            },
          ],
        },
      ],
    },
  ],
  options: [
    {
      name: "--webdriver",
      description: "WebDriver server URL (default: SB_WEBDRIVER_URL, else http://localhost:4444)",
      isPersistent: true,
      args: {
        name: "URL",
      },
    },
    {
      name: "--browser",
      description: "Browser engine to launch (SB_BROWSER; default: chrome, or the config file's)",
      isPersistent: true,
      args: {
        name: "BROWSER",
        suggestions: ["chrome", "chromium", "edge", "firefox", "brave", "comet", "opera", "vivaldi", "safari", "ie", "cft", "chs"],
      },
    },
    {
      name: "--vivaldi",
      description: "Use Vivaldi (SB_BROWSER=vivaldi)",
      isPersistent: true,
    },
    {
      name: "--headed",
      description: "Run the browser in headed mode (SB_HEADLESS=false)",
      isPersistent: true,
    },
    {
      name: "--headless",
      description: "Run the browser in headless mode (SB_HEADLESS)",
      isPersistent: true,
    },
    {
      name: "--cdp",
      description: "Enable Chrome DevTools Protocol mode (SB_MODE=cdp)",
      isPersistent: true,
    },
    {
      name: "--uc",
      description: "Enable undetected-chromedriver style evasions (SB_MODE=uc)",
      isPersistent: true,
    },
    {
      name: "--user-agent",
      description: "Override the default user agent string (SB_USER_AGENT)",
      isPersistent: true,
      args: {
        name: "USER_AGENT",
      },
    },
    {
      name: ["-a", "--agent"],
      description: "Alias for --user-agent (SB_USER_AGENT)",
      isPersistent: true,
      args: {
        name: "AGENT",
      },
    },
    {
      name: "--locale",
      description: "Locale string for the browser context (SB_LOCALE)",
      isPersistent: true,
      args: {
        name: "LOCALE",
      },
    },
    {
      name: ["--start-page", "--url", "--start_page"],
      description: "Page the browser opens first, Python's --start-page (SB_START_PAGE; aliases --url and --start_page)",
      isPersistent: true,
      args: {
        name: "URL",
      },
    },
    {
      name: ["--save-screenshot", "--save_screenshot"],
      description: "Save a screenshot to latest_logs/ just before the browser closes, and print its path (SB_SAVE_SCREENSHOT)",
      isPersistent: true,
    },
    {
      name: "--ad-block",
      description: "Refuse the requests of ad and tracker hosts (SB_AD_BLOCK; Chromium WebDriver sessions)",
      isPersistent: true,
    },
    {
      name: "--proxy",
      description: "Proxy (SB_PROXY; host:port or scheme://host:port); with --proxy-list, a name from the list",
      isPersistent: true,
      args: {
        name: "PROXY",
      },
    },
    {
      name: "--proxy-list",
      description: "File of proxies to choose from; without --proxy a random one is used (SB_PROXY_LIST)",
      isPersistent: true,
      args: {
        name: "FILE",
        template: "filepaths",
      },
    },
    {
      name: "--proxy-pac-url",
      description: "URL to a proxy auto-config (PAC) file (SB_PROXY_PAC_URL)",
      isPersistent: true,
      args: {
        name: "PROXY_PAC_URL",
      },
    },
    {
      name: "--user-data-dir",
      description: "Path to a persistent browser user-data directory (SB_USER_DATA_DIR)",
      isPersistent: true,
      args: {
        name: "USER_DATA_DIR",
        template: "folders",
      },
    },
    {
      name: "--extension-dir",
      description: "Path to an unpacked extension directory (SB_EXTENSION_DIR)",
      isPersistent: true,
      args: {
        name: "EXTENSION_DIR",
        template: "folders",
      },
    },
    {
      name: ["--reuse-session", "--reuse_session", "--rs"],
      description: "Share browsers among the tests of the run (SB_REUSE_SESSION)",
      isPersistent: true,
    },
    {
      name: ["--rcs", "--reuse-class-session", "--reuse_class_session"],
      description: "Share a browser among the tests of one Rust module (SB_REUSE_CLASS_SESSION)",
      isPersistent: true,
    },
    {
      name: "--mobile",
      description: "Use a mobile device emulation profile (SB_MOBILE)",
      isPersistent: true,
    },
    {
      name: ["--esc-end", "--esc_end", "--ee"],
      description: "End the current test when ESC is pressed in the browser (SB_ESC_END)",
      isPersistent: true,
    },
    {
      name: ["--rec-sb-cdp", "--rec_sb_cdp"],
      description: "Write recordings as pure CDP code (SB_REC_SB_CDP; sb_cdp Page and Locator calls)",
      isPersistent: true,
    },
    {
      name: ["-c", "--config"],
      description: "Path to a TOML/JSON settings file (SB_SETTINGS_FILE)",
      isPersistent: true,
      args: {
        name: "CONFIG",
        template: "filepaths",
      },
    },
    {
      name: "--fingerprint",
      description: "Make every browser the command starts present the fingerprint in FILE (SB_FINGERPRINT)",
      isPersistent: true,
      args: {
        name: "FILE",
        template: "filepaths",
      },
    },
    {
      name: "--plugin",
      description: "Turn on a built-in plugin in the browsers the command starts (SB_PLUGINS; repeatable)",
      isPersistent: true,
      isRepeatable: true,
      args: {
        name: "NAME",
      },
    },
    {
      name: "--no-plugins",
      description: "Disable every plugin from settings files and SB_PLUGINS for this run",
      isPersistent: true,
    },
    {
      name: "--plugins-dir",
      description: "Directory holding user-installed plugins and their registry (SB_PLUGINS_DIR)",
      isPersistent: true,
      args: {
        name: "DIR",
        template: "folders",
      },
    },
    {
      name: "--plugin-opt",
      description: "Set one option of a plugin, NAME.KEY=VALUE with a TOML VALUE (repeatable)",
      isPersistent: true,
      isRepeatable: true,
      args: {
        name: "NAME.KEY=VALUE",
      },
    },
    {
      name: "--binary-location",
      description: "The browser binary to run (SB_CHROME_BIN)",
      isPersistent: true,
      args: {
        name: "PATH",
        template: "filepaths",
      },
    },
    {
      name: "--mode",
      description: "The driver mode: webdriver, cdp or uc (SB_MODE)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--chrome",
      description: "Run Chrome (SB_BROWSER=chrome)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "CHROME",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--edge",
      description: "Run Edge (SB_BROWSER=edge)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "EDGE",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--firefox",
      description: "Run Firefox (SB_BROWSER=firefox)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "FIREFOX",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--brave",
      description: "Run Brave (SB_BROWSER=brave)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "BRAVE",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--comet",
      description: "Run Comet (SB_BROWSER=comet)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "COMET",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--opera",
      description: "Run Opera (SB_BROWSER=opera)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "OPERA",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--safari",
      description: "Run Safari (SB_BROWSER=safari)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "SAFARI",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--ie",
      description: "Run Internet Explorer (SB_BROWSER=ie)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "IE",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--cft",
      description: "Run Chrome for Testing (SB_BROWSER=cft)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "CFT",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--chs",
      description: "Run chrome-headless-shell (SB_BROWSER=chs)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "CHS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--chromium",
      description: "Run Chromium (SB_BROWSER=chromium)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "CHROMIUM",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--headless1",
      description: "Run headless with chrome-headless-shell (Chrome's old headless mode) (SB_HEADLESS1)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "HEADLESS1",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--locale-code",
      description: "The browser language code, such as fr or ar_eg (SB_LOCALE_CODE)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--server",
      description: "The Selenium Grid server to connect to (SB_SERVER)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--port",
      description: "The port of the Selenium Grid server (SB_PORT)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--protocol",
      description: "The protocol of the Selenium Grid server: http or https (SB_PROTOCOL)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--chromium-arg",
      description: "Extra Chromium switches, separated by commas (SB_CHROMIUM_ARG)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--dark-mode",
      description: "Force Chrome's dark theme on web pages (SB_DARK_MODE)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "DARK_MODE",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--devtools",
      description: "Open the developer tools with each tab (headed only) (SB_DEVTOOLS)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "DEVTOOLS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--disable-features",
      description: "Chromium features to switch off, separated by commas (SB_DISABLE_FEATURES)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--disable-gpu",
      description: "Switch the GPU off (SB_DISABLE_GPU)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "DISABLE_GPU",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--disable-ws",
      description: "Switch web security off (SB_DISABLE_WS)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "DISABLE_WS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--guest-mode",
      description: "Open the browser as a guest (SB_GUEST_MODE)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "GUEST_MODE",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--incognito",
      description: "Open the browser in an incognito window (SB_INCOGNITO)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "INCOGNITO",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--host-resolver-rules",
      description: "Chromium rules that map host names to addresses (SB_HOST_RESOLVER_RULES)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--no-sandbox",
      description: "Start Chromium without its sandbox (SB_NO_SANDBOX)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "NO_SANDBOX",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--no-tt",
      description: "Skip --test-type when launching Chromium (SB_NO_TT)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "NO_TT",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--swiftshader",
      description: "Render with SwiftShader, a software WebGL renderer (SB_SWIFTSHADER)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "SWIFTSHADER",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--enable-3d-apis",
      description: "Keep the GPU on in a headless session, for WebGL (SB_ENABLE_3D_APIS)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "ENABLE_3D_APIS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--maximize",
      description: "Maximize the browser window (SB_MAXIMIZE)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "MAXIMIZE",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--block-images",
      description: "Do not load images (SB_BLOCK_IMAGES)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "BLOCK_IMAGES",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--disable-js",
      description: "Turn JavaScript off (SB_DISABLE_JS)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "DISABLE_JS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--disable-cookies",
      description: "Refuse every cookie (SB_DISABLE_COOKIES)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "DISABLE_COOKIES",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--do-not-track",
      description: "Send the DNT: 1 header (SB_DO_NOT_TRACK)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "DO_NOT_TRACK",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--external-pdf",
      description: "Download PDF files instead of showing them (SB_EXTERNAL_PDF)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "EXTERNAL_PDF",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--enable-sync",
      description: "Leave Chrome Sync on (SB_ENABLE_SYNC)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "ENABLE_SYNC",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--enable-popup-blocking",
      description: "Keep popup blocking on in UC/CDP mode (SB_ENABLE_POPUP_BLOCKING)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "ENABLE_POPUP_BLOCKING",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--disable-csp",
      description: "Strip the Content Security Policy from every response (SB_DISABLE_CSP)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "DISABLE_CSP",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--use-auto-ext",
      description: "Keep Chrome's automation extension (SB_USE_AUTO_EXT)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "USE_AUTO_EXT",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--proxy-driver",
      description: "Download the driver through the proxy (SB_PROXY_DRIVER)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "PROXY_DRIVER",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--page-load-strategy",
      description: "How long a navigation waits: normal, eager or none (SB_PAGE_LOAD_STRATEGY)",
      isPersistent: true,
      args: {
        name: "STRATEGY",
        suggestions: ["normal", "eager", "none"],
      },
    },
    {
      name: "--window-size",
      description: "The window size: WIDTH,HEIGHT (SB_WINDOW_SIZE)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--window-position",
      description: "The window position: X,Y (SB_WINDOW_POSITION)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--device-metrics",
      description: "Emulate a phone screen: WIDTH,HEIGHT,PIXEL_RATIO (SB_DEVICE_METRICS)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--proxy-bypass-list",
      description: "Hosts that skip the proxy (SB_PROXY_BYPASS_LIST)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--proxy-preset",
      description: "Local intercepting proxy preset: burp, zap, mitmproxy, charles or proxyman (SB_PROXY_PRESET)",
      isPersistent: true,
      args: {
        name: "PRESET",
        suggestions: ["burp", "zap", "mitmproxy", "charles", "proxyman"],
      },
    },
    {
      name: "--ca-cert",
      description: "PEM or DER CA certificate trusted via SPKI SHA-256 pin without disabling CORS (SB_CA_CERT)",
      isPersistent: true,
      args: {
        name: "PATH",
        template: "filepaths",
      },
    },
    {
      name: "--accept-insecure-certs",
      description: "Accept untrusted TLS certificates without disabling CORS or Same-Origin Policy (SB_ACCEPT_INSECURE_CERTS)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "ACCEPT_INSECURE_CERTS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--driver-version",
      description: "The driver version: a number, latest, stable, beta, ... (SB_DRIVER_VERSION)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--cap-file",
      description: "A JSON file of capabilities to add to the session's (SB_CAP_FILE)",
      isPersistent: true,
      args: {
        name: "PATH",
        template: "filepaths",
      },
    },
    {
      name: "--cap-string",
      description: "A JSON object of capabilities to add to the session's (SB_CAP_STRING)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--extension-zip",
      description: "Extension .zip or .crx files to load, separated by commas (SB_EXTENSION_ZIP)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--firefox-arg",
      description: "Firefox arguments, separated by commas (SB_FIREFOX_ARG)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--firefox-pref",
      description: "Firefox preferences, NAME:VALUE separated by commas (SB_FIREFOX_PREF)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--xvfb",
      description: "Open a virtual display for a headed browser on Linux (SB_XVFB)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "XVFB",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--xvfb-metrics",
      description: "The virtual display size: WIDTH,HEIGHT (SB_XVFB_METRICS)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: "--remote-debug",
      description: "Open Chrome's remote debugger on port 9222 (SB_REMOTE_DEBUG)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "REMOTE_DEBUG",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--log-cdp-events",
      description: "Log the DevTools Protocol events (SB_LOG_CDP_EVENTS)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "LOG_CDP_EVENTS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--uc-cdp-events",
      description: "Log the DevTools Protocol events in undetected mode (SB_UC_CDP_EVENTS)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "UC_CDP_EVENTS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--demo",
      description: "Highlight each element and pause after an action (SB_DEMO)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "DEMO",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--slow",
      description: "Pause briefly after each action (SB_SLOW)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "SLOW",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--demo-sleep",
      description: "Seconds to pause after each action in demo mode (SB_DEMO_SLEEP)",
      isPersistent: true,
      args: {
        name: "SECONDS",
      },
    },
    {
      name: "--message-duration",
      description: "Seconds a message stays on the page (SB_MESSAGE_DURATION)",
      isPersistent: true,
      args: {
        name: "SECONDS",
      },
    },
    {
      name: "--skip-js-waits",
      description: "Do not wait for the page's JavaScript to settle (SB_SKIP_JS_WAITS)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "SKIP_JS_WAITS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--highlights",
      description: "How many times to flash a highlighted element (SB_HIGHLIGHTS)",
      isPersistent: true,
      args: {
        name: "COUNT",
      },
    },
    {
      name: "--interval",
      description: "Seconds between the steps of a tour or presentation (SB_INTERVAL)",
      isPersistent: true,
      args: {
        name: "SECONDS",
      },
    },
    {
      name: "--verify-delay",
      description: "Seconds to wait before each MasterQA verification (SB_VERIFY_DELAY)",
      isPersistent: true,
      args: {
        name: "SECONDS",
      },
    },
    {
      name: "--check-js",
      description: "Check each page for JavaScript errors after it opens (SB_CHECK_JS)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "CHECK_JS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--wait-for-angularjs",
      description: "Wait for AngularJS after opening a page and clicking (SB_WAIT_FOR_ANGULARJS)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "WAIT_FOR_ANGULARJS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--disable-beforeunload",
      description: "Remove the beforeunload prompt after each page opens (SB_DISABLE_BEFOREUNLOAD)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "DISABLE_BEFOREUNLOAD",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--visual-baseline",
      description: "Set the visual baselines again instead of comparing (SB_VISUAL_BASELINE)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "VISUAL_BASELINE",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--crumbs",
      description: "Delete the cookies when a reused browser is handed to the next test (SB_CRUMBS)",
      isPersistent: true,
      requiresSeparator: true,
      args: {
        name: "CRUMBS",
        isOptional: true,
        suggestions: ["true", "false"],
      },
    },
    {
      name: "--timeout-multiplier",
      description: "Multiply the default waits by this number (SB_TIMEOUT_MULTIPLIER)",
      isPersistent: true,
      args: {
        name: "VALUE",
      },
    },
    {
      name: ["--rec", "--recorder", "--record", "--codegen"],
      description: "Record the browser actions as a test (SB_RECORDER)",
      isPersistent: true,
    },
    {
      name: ["--rec-print", "--rec_print"],
      description: "Print the recording when the test ends (SB_REC_PRINT)",
      isPersistent: true,
    },
    {
      name: ["--rec-gherkin", "--rec_gherkin"],
      description: "Also write the recording as a Gherkin feature (SB_REC_GHERKIN)",
      isPersistent: true,
    },
    {
      name: ["--rec-script", "--rec_script"],
      description: "Write the recording as a script, not a test (SB_REC_SCRIPT)",
      isPersistent: true,
    },
    {
      name: ["--rec-sleep", "--record-sleep", "--rec_sleep", "--record_sleep"],
      description: "Keep the sleeps of the recording (SB_REC_SLEEP)",
      isPersistent: true,
    },
  ],
};

export default completionSpec;
