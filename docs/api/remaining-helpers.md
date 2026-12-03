---
title: "Remaining BaseCase Helpers"
sidebarTitle: "More helpers"
---

{/* layout-tree-component:start */}

export const LayoutTree = ({ children }) => (
  <div className="not-prose layout-tree" style={{ margin: "1.25rem 0", fontFamily: "var(--font-sans)", fontSize: "14px", color: "var(--text-secondary)" }}>
    <style>{`
      .layout-tree summary { list-style: none; }
      .layout-tree summary::-webkit-details-marker { display: none; }
      .layout-tree .lt-row:hover { background-color: var(--surface-subtle); }
      .layout-tree .lt-fold { color: #d5a910; }
      .dark .layout-tree .lt-fold { color: #ffd452; }
      .layout-tree .lt-fold-closed { display: none; }
      .layout-tree details:not([open]) summary .lt-fold-open { display: none; }
      .layout-tree details:not([open]) summary .lt-fold-closed { display: flex; }
      .layout-tree .lt-hl { color: var(--primary); background-color: color-mix(in srgb, var(--primary) 8%, transparent); }
      .dark .layout-tree .lt-hl { color: var(--primary-light); }
      .layout-tree .lt-ic-gray { color: #84848a; }
      .dark .layout-tree .lt-ic-gray { color: #adadb1; }
      .layout-tree .lt-ic-blue { color: #1a85d4; }
      .dark .layout-tree .lt-ic-blue { color: #69b1ff; }
      .layout-tree .lt-ic-cyan { color: #1ca1c7; }
      .dark .layout-tree .lt-ic-cyan { color: #68cdf2; }
      .layout-tree .lt-ic-green { color: #199f43; }
      .dark .layout-tree .lt-ic-green { color: #5ecc71; }
      .layout-tree .lt-ic-indigo { color: #693acf; }
      .dark .layout-tree .lt-ic-indigo { color: #9d6afb; }
      .layout-tree .lt-ic-orange { color: #d47628; }
      .dark .layout-tree .lt-ic-orange { color: #ffa359; }
      .layout-tree .lt-ic-pink { color: #d32a61; }
      .dark .layout-tree .lt-ic-pink { color: #ff678d; }
      .layout-tree .lt-ic-purple { color: #a631be; }
      .dark .layout-tree .lt-ic-purple { color: #d568ea; }
      .layout-tree .lt-ic-red { color: #d52c36; }
      .dark .layout-tree .lt-ic-red { color: #ff6762; }
      .layout-tree .lt-ic-yellow { color: #d5a910; }
      .dark .layout-tree .lt-ic-yellow { color: #ffd452; }
    `}</style>
    {children}
  </div>
)

export const LayoutRow = ({ icon, name, note, highlight = false, button = false }) => (
  <div className={highlight ? "lt-row lt-hl" : "lt-row"} style={{ display: "flex", alignItems: "flex-start", gap: "6px", minHeight: "30px", padding: "5px 8px", margin: "0 2px", borderRadius: "6px", lineHeight: "20px", cursor: button ? "pointer" : "default" }}>
    <span style={{ width: "16px", height: "20px", flexShrink: 0, display: "flex", alignItems: "center", justifyContent: "center", color: highlight ? "inherit" : "var(--text-muted)" }}>{icon}</span>
    <span style={{ whiteSpace: "nowrap", fontFamily: "var(--font-mono, ui-monospace, SFMono-Regular, Menlo, monospace)", fontSize: "13px", fontWeight: 600, color: highlight ? "inherit" : "var(--text-primary)" }}>{name}</span>
    {note ? <span style={{ color: "var(--text-muted)", fontSize: "13px", fontStyle: "italic", marginLeft: "10px", opacity: 0.9 }}>{note}</span> : null}
  </div>
)

export const LayoutFolderIcon = ({ kind }) => (
  <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
    {kind === "empty" ? (
      <path fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinejoin="round" d="M2 4.2A1.2 1.2 0 0 1 3.2 3h3.1c.32 0 .62.13.85.35L8.4 4.6h4.4A1.2 1.2 0 0 1 14 5.8v6a1.2 1.2 0 0 1-1.2 1.2H3.2A1.2 1.2 0 0 1 2 11.8z" />
    ) : kind === "open" ? (
      <g fill="currentColor">
        <path opacity=".5" d="M1.5 4A1.5 1.5 0 0 1 3 2.5h3.38a1.5 1.5 0 0 1 1.06.44L8.5 4H13a1.5 1.5 0 0 1 1.5 1.5V7H4.2a1.5 1.5 0 0 0-1.4.95L1.5 11.3z" />
        <path d="M4.2 8h10.6a.7.7 0 0 1 .65.95l-1.6 4.1a1.5 1.5 0 0 1-1.4.95H2.2a.7.7 0 0 1-.65-.95l1.25-3.2A1.5 1.5 0 0 1 4.2 8z" />
      </g>
    ) : (
      <g fill="currentColor">
        <path d="M1.5 4A1.5 1.5 0 0 1 3 2.5h3.38a1.5 1.5 0 0 1 1.06.44L8.5 4H1.5z" />
        <path opacity=".6" d="M1.5 4.5V12A1.5 1.5 0 0 0 3 13.5h10a1.5 1.5 0 0 0 1.5-1.5V6A1.5 1.5 0 0 0 13 4.5z" />
      </g>
    )}
  </svg>
)

export const LayoutFileIcon = () => (
  <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
    <path fill="currentColor" opacity=".5" d="M8 1v3a3 3 0 0 0 3 3h3v5.5a2.5 2.5 0 0 1-2.5 2.5h-7A2.5 2.5 0 0 1 2 12.5v-9A2.5 2.5 0 0 1 4.5 1z" />
    <path fill="currentColor" d="M9.5 1a.5.5 0 0 1 .354.146l4 4A.5.5 0 0 1 14 5.5V6h-3a2 2 0 0 1-2-2V1z" />
  </svg>
)

export const LayoutDir = ({ name, note, open = false, highlight = false, children }) =>
  children ? (
    <details open={open}>
      <summary>
        <LayoutRow icon={<span className={highlight ? "" : "lt-fold"} style={{ display: "flex" }}><span className="lt-fold-open" style={{ display: "flex" }}><LayoutFolderIcon kind="open" /></span><span className="lt-fold-closed"><LayoutFolderIcon kind="closed" /></span></span>} name={name} note={note} highlight={highlight} button />
      </summary>
      <div style={{ marginLeft: "17.5px", borderLeft: "1px solid var(--border-subtle)", paddingLeft: "6px" }}>
        {children}
      </div>
    </details>
  ) : (
    <LayoutRow icon={<span className={highlight ? "" : "lt-fold"} style={{ display: "flex" }}><LayoutFolderIcon kind="empty" /></span>} name={name} note={note} highlight={highlight} />
  )

export const layoutIconColor = (name) => {
  const n = String(name).toLowerCase()
  const ext = n.includes(".") ? n.split(".").pop() : ""
  if (n === "dockerfile" || n.startsWith("dockerfile.") || n.startsWith("docker-compose")) return "blue"
  if (["rs", "json", "jsonc", "html", "htm", "zip", "gz", "tgz", "crx", "xpi", "swift", "svg"].includes(ext)) return "orange"
  if (["ts", "tsx", "mts", "cts", "py"].includes(ext)) return "blue"
  if (["js", "mjs", "cjs", "jsx"].includes(ext)) return "yellow"
  if (["md", "mdx", "sh", "bash", "zsh", "fish", "ps1"].includes(ext)) return "green"
  if (["css", "scss"].includes(ext)) return "indigo"
  if (["png", "jpg", "jpeg", "gif", "webp", "ico"].includes(ext)) return "pink"
  if (ext === "go") return "cyan"
  return "gray"
}

export const LayoutFile = ({ name, note, highlight = false }) => (
  <LayoutRow icon={<span className={highlight ? "" : "lt-ic-" + layoutIconColor(name)} style={{ display: "flex" }}><LayoutFileIcon /></span>} name={name} note={note} highlight={highlight} />
)

{/* layout-tree-component:end */}

This guide covers additional `BaseCase` helpers that close the parity gap with
Python SeleniumBase. These helpers handle page artifacts, window introspection,
on-page messaging, console logs, traffic generation, charts, and deferred
assertions.

<Info>

**What you will learn**

- How to save screenshots and page source.
- How to inspect and manipulate the browser window.
- How to post messages and read console logs.
- How to use deferred assertions for soft failures.

</Info>

## Page artifacts

```rust
let screenshot = sb.save_screenshot("home.png").await?;
let source = sb.save_page_source("home.html").await?;
```

Both methods return a `PathBuf` pointing to the saved file in the logs directory
(`latest_logs/`).

<Warning>

The name must be a plain file name: `"../home.png"` or `"/tmp/home.png"` is
refused with an `InvalidConfig` error instead of writing outside the logs
directory. A file of the same name is replaced.

</Warning>

For an exact
path of your own, use `save_screenshot_to_path`. Files the framework names
itself (`save_screenshot_to_logs`) never replace an earlier one.

## Reading text from the screen (OCR)

<Badge color="purple">Plugin: seleniumbase-rs-plugin-ocr</Badge>

OCR model resolution and PNG text extraction live in
`seleniumbase-rs-plugin-ocr` inside
[seleniumbase-rs-plugins](https://github.com/MustCodeAl/seleniumbase-rs-plugins).
Add `seleniumbase-rs-plugin-ocr` from
`seleniumbase-rs-plugins` to read text from page screenshots or PNG bytes via its
task or library helpers (`OCR_MODELS`, `resolve_models_dir`, `validate_png_header`).

<Info>

On a machine without network access, set `SB_OCR_MODELS` to a folder that holds
`text-detection.rten` and `text-recognition.rten`.

</Info>

The cache folder, by system:

<CodeGroup>

```text macOS
~/Library/Caches/seleniumbase-rs/ocr
```

```text Linux
~/.cache/seleniumbase-rs/ocr
```

```text Windows
%LOCALAPPDATA%\seleniumbase-rs\ocr
```

</CodeGroup>

## Visual regression testing (pixels)

<Badge color="blue">Feature: visual</Badge>

`check_window` is the port of Python's: it compares the page's *layout*, the
tags of the HTML and their attributes, and keeps the screenshot only for a
person to look at. A new colour, font, image or position that leaves the HTML
alone passes it. With the `visual` feature, `assert_visual_match` compares the
*pixels* instead:

```rust
sb.open("https://example.com").await?;
sb.check_window("home", 3).await?;     // the layout, as in Python
sb.assert_visual_match("home").await?;   // the screenshot, by structural similarity
```

The first run saves the screenshot as `visual_baseline/<test>/home.png`, where
`<test>` is the test's whole path: the test binary (the crate, or the file in
`tests/`), the module path and the function, joined with `.`, such as
`cart.checkout.renders`, so tests of the same name in other modules or files
keep separate baselines. (`check_window` names its folder after the function
alone, as Python does.) Later runs compare with it and fail with `AssertionFailed` when the
similarity is below 0.999; the failure leaves two more files next to the baseline:

<LayoutTree>
  <LayoutDir name="visual_baseline" open>
    <LayoutDir name="<test>" open note="the test's whole path, such as cart.checkout.renders">
      <LayoutFile name="home.png" highlight note="the baseline, saved by the first run" />
      <LayoutFile name="home.actual.png" note="the new screenshot, left by a failing run" />
      <LayoutFile name="home.diff.png" note="the new screenshot in grey with what changed painted red" />
    </LayoutDir>
  </LayoutDir>
</LayoutTree>

A screenshot of another size fails without
a comparison: set a fixed window size for visual tests. Run once with
`RunSettingsBuilder::reset_visual_baseline(true)` to accept intended changes, as
for `check_window`.

For another folder or threshold, or with the pure CDP engine, use
`seleniumbase_rs::visual::VisualBaseline` directly. `check_page` takes a
`BaseCase` or an `sb_cdp::Page`, and `check` takes PNG bytes:

```rust
use seleniumbase_rs::visual::{VisualBaseline, VisualOutcome};

let baselines = VisualBaseline::builder().dir("tests/visual").threshold(0.9995).build()?;
match baselines.check_page("checkout", &page).await? {
    VisualOutcome::Created { baseline } => println!("saved {}", baseline.display()),
    VisualOutcome::Matched { score } => println!("matched, {score:.5}"),
    _ => {}
}
let logo = baselines.check("logo", &std::fs::read("logo.png")?)?;
```

The score is the mean structural similarity (SSIM over 8 × 8 pixel windows) of
the red, green and blue channels, the lowest of the three: 1.0 for identical
images. Because it is a mean over the whole screenshot, a small change moves it
little: in headless Chrome at 800 × 600 a rewritten 48 px heading scored 0.980
and failed, while one changed word of 16 px text scored 0.99926 and passed. To
catch changes that small, compare a screenshot of the element, or raise the
threshold. Rendering differs between machines and Chrome versions, so keep
baselines per platform. The rustdoc of `seleniumbase_rs::visual` explains the
algorithm and the threshold in full; `tests/visual_chrome.rs` runs both
engines against a real Chrome.

## Window introspection

```rust
let (x, y, width, height) = sb.window_rect().await?;
sb.maximize().await?;
sb.minimize().await?;
```

## On-page messaging

```rust
sb.post_success_message("Operation completed").await?;
sb.post_error_message("Something went wrong").await?;
sb.post_message("Transient message")
    .duration(Duration::from_secs(3))
    .await?;
sb.post_message("Quick note").pause(false).style(MessageStyle::Info).await?;
```

These helpers show a message with Python's Messenger widget in a corner of the
page, useful for demos or MasterQA reports. `duration`, `pause` and `style` are
Python's keyword arguments, written as builder methods. The message is HTML, as
in Python, and goes away after its duration or, without one, the run's message
duration; in a headless browser or on a virtual display that is at most 0.75 s.
Each call returns 0.15 s after the message has gone, like Python's `pause=True`,
unless `.pause(false)` says not to wait. A page that cannot load Messenger gets
` * INFO message: text` printed instead.

## Console logs

```rust
sb.start_recording_console_logs().await?;
// Write to the browser console, as Python's console_log_string and
// console_log_script(script) do:
sb.console_log_string("Custom log entry").await?;
sb.console_log_script("document.title").await?;
let logs = sb.recorded_console_logs().await?;
```

## Referral / traffic helpers

```rust
// Open the blog, build a link to the shop in it and click the link.
sb.generate_referral("https://example.com/blog", "https://example.com/shop", None).await?;
// The same, ten times, and click `#add-to-cart` on the shop page each time.
sb.generate_traffic(
    "https://example.com/blog",
    "https://example.com/shop",
    10,
    Some("#add-to-cart"),
).await?;
// Click through a list of pages, one link in each page to the next one,
// starting from the page the browser is on.
sb.generate_referral_chain(&["https://example.com/a", "https://example.com/b"]).await?;
sb.generate_traffic_chain(&["https://example.com/a", "https://example.com/b"], 3).await?;
```

These are real click-throughs, as Python's are: the start page gets a link to the
destination in place of its body, the link is clicked, and the destination
receives a `Referer` header naming the start page. (Chrome's default referrer
policy sends the whole address to a page of the same origin and the origin alone
to a page of another origin.) Pass an empty string as the start page to begin on
the page the browser is on. A page that is not a valid URL, or a chain of fewer
than two pages, is refused before anything is clicked.

<Note>

Earlier versions of this crate returned the URL with a `?ref=` parameter added
instead, which sends no `Referer` at all.

</Note>

## Multi-series charts

```rust
sb.create_bar_chart("Sales").await?;
sb.add_data_point("Jan", 100).await?;
sb.add_data_point("Feb", 150).await?;
sb.add_series_to_chart("Last Year", &[("Jan".into(), 80), ("Feb".into(), 120)]).await?;
let path = sb.display_chart().await?;
```

## Deferred assertions

Deferred assertions check the page at once, collect the failures with the URL
of the page they saw, and only fail the test when `process_deferred_asserts` is
called:

```rust
sb.deferred_assert_element_present("#result").await?;
sb.deferred_assert_exact_text("Done", "#result").await?;
sb.process_deferred_asserts().await?;
```

Use them when you want to validate many independent conditions and report all
failures at once.

## Running the example

```bash
cargo run --example remaining_helpers
```

The example demonstrates many of these helpers in sequence, and checks the
effect of each one, so a run that finishes has shown that the helper did what
its name says. It needs Chrome and a matching chromedriver, but not the network:
it opens a page it serves from `127.0.0.1` (the `examples/local_site` module that
the browser examples share). The screenshot, page source and chart land in
`latest_logs/`.

## Complete additional `BaseCase` methods

The tables below list every remaining indexed `BaseCase` parity helper and alias so all **872** methods in `api_index.json` are searchable in this reference. Expand any group to browse its methods.

<AccordionGroup>
<Accordion title="Assertions and waits (77 methods)">

| Method | Description |
|---|---|
| `assert_almost_equal(first, second, delta)` | Asserts that two floats are equal within `delta`. |
| `assert_any_of_elements_present(selectors)` | Asserts that at least one selector in `selectors` is present. |
| `assert_attribute_not_present(selector, attribute)` | Asserts that the attribute named `attribute` is not present on `css`. |
| `assert_attribute_present(selector, attribute)` | Asserts that the attribute named `attribute` is present on `css`. |
| `assert_data_in_downloaded_file(data, filename)` | Asserts that the downloaded file `filename` contains `data` (ignoring whitespace at its ends), waiting up to the default timeout for the file to arrive. The data comes first and th |
| `assert_downloaded_file_regex(regex)` | Asserts that the name of a downloaded file matches `regex`, waiting up to the default timeout (`set_timeout`) for a download that is still being written, as Python's `assert_downlo |
| `assert_element_not_present(selector)` | Alias for `assert_element_absent`. |
| `assert_elements(selectors)` | Asserts that every selector in `selectors` is displayed, waiting for each up to the default timeout, as Python's `assert_elements` does. |
| `assert_elements_present(selectors)` | Asserts that every selector in `selectors` is in the DOM, waiting for each up to the default timeout. |
| `assert_elements_visible(selectors)` | Asserts that every selector in `selectors` is visible. |
| `assert_equal_msg(actual, expected, essage)` | Fails the test unless `actual` equals `expected`, with a custom message. |
| `assert_equals(first, second)` | Alias for `assert_equal`. |
| `assert_exact_text_not_visible(ext, selector)` | Asserts that `text` is not the visible text of `css`, giving the text up to the default timeout to go away. The text comes first and the selector second, as in Python's `assert_exa |
| `assert_false_msg(condition, essage)` | Fails the test unless `condition` is false, with a custom message. |
| `assert_is(first, second)` | Asserts that two references point to the same object. |
| `assert_is_instance(value, ype_name)` | Asserts that `value` is an instance of the type named by `type_name`. |
| `assert_is_not(first, second)` | Asserts that two references do not point to the same object. |
| `assert_link_status_code_is_not_404(rl)` | Asserts that the link at `url` does not return HTTP 404. |
| `assert_no_broken_links()` | Alias for `assert_no_404_errors`. |
| `assert_no_html_issues()` | Asserts that the current page source has no HTML inspector issues. |
| `assert_none(value)` | Asserts that `value` is `None`. |
| `assert_none_msg(value, essage)` | Fails the test if `value` is Some, with a custom message. |
| `assert_not_almost_equal(first, second, delta)` | Asserts that two floats are not equal within `delta`. |
| `assert_not_equal_msg(actual, not_expected, essage)` | Fails the test unless `actual` does not equal `not_expected`, with a custom message. |
| `assert_not_equals(first, second)` | Alias for `assert_not_equal`. |
| `assert_not_is_instance(value, ype_name)` | Asserts that `value` is not an instance of the type named by `type_name`. |
| `assert_not_none(value)` | Asserts that `value` is not `None`. |
| `assert_not_none_msg(value, essage)` | Fails the test if `value` is None, with a custom message, returning the value. |
| `assert_partial_link_text(ext)` | Asserts that `text` appears inside a link (`<a>`) element as a substring. |
| `assert_shadow_element(selector)` | Asserts that a shadow-pierced element exists, waiting up to the case's timeout for it. The same as `assert_element_present`, which reads the same selectors. |
| `assert_shadow_text(ext, selector)` | Asserts that text appears inside a shadow-pierced element, waiting up to the case's timeout for it. The text comes first and the selector second, like `assert_text`, which this is. |
| `assert_title_contains(expected)` | Executes the `assert_title_contains` action, waiting up to the default timeout. |
| `assert_true_msg(condition, essage)` | Fails the test unless `condition` is true, with a custom message. |
| `assert_url_matches(regex)` | Asserts that the current URL matches `regex`. |
| `assert_url_not_contains(substring)` | Asserts that the current URL does not contain `substring`. |
| `assert_with(essage, f)` | Evaluates a closure and returns its result, or fails with `message`. |
| `block_ads()` | Block common ad elements on the current page. |
| `click_partial_link_text(partial_link_text)` | Executes the `click_partial_link_text` action. |
| `click_xpath(xpath)` | Click the element matching the given XPath. |
| `delayed_assert_element(selector)` | Alias for `deferred_assert_element`. |
| `delayed_assert_element_present(selector)` | Alias for `deferred_assert_element_present`. |
| `delayed_assert_exact_text(ext, selector)` | Alias for `deferred_assert_exact_text`: the text comes first and the selector second. |
| `delayed_assert_non_empty_text(selector)` | Alias for `deferred_assert_non_empty_text`. |
| `delayed_assert_text(ext, selector)` | Alias for `deferred_assert_text`: the text comes first and the selector second. |
| `delayed_check_window(name, level)` | Alias for `deferred_check_window`. |
| `domain_url(rl)` | Extracts the domain (scheme, host and a port that is not the scheme's default) from `url`, as Python's `get_domain_url(url)` does: `http://localhost:8080` for `http://localhost:808 |
| `execute_active_css_js()` | Injects the active-CSS helper script into the current page. |
| `image_url(selector)` | Get the `src` URL of an image element. |
| `is_link_text_visible(link_text)` | Executes the `is_link_text_visible` action. |
| `is_partial_link_text_visible(partial_link_text)` | Executes the `is_partial_link_text_visible` action. |
| `jquery_click(selector)` | Click the element using jQuery if available, otherwise fall back to JS click. |
| `js_click_all(selector)` | JavaScript-click all elements matching `css`. |
| `js_click_if_present(selector)` | JavaScript-click the element only if it is present in the DOM. |
| `process_delayed_asserts()` | Alias for `process_deferred_asserts`. |
| `property_value(selector, property)` | Alias for `property`. |
| `reset_window_size()` | Reset window size to the default 1280x720. |
| `set_text(selector, ext)` | Sets the text of the element at `selector` with a script: the `value` of an `<input>` or `<textarea>` (firing `input` and `change`, as a user's typing would), the `textContent` of  |
| `update_text(selector, ext)` | Clears the field `css` and types `text` into it. The same as `type_text`, as in Python, where `update_text` and `type` are one method: it waits for the element to be displayed, and |
| `wait_for_and_accept_alert(imeout)` | Executes the `wait_for_and_accept_alert` action. |
| `wait_for_and_dismiss_alert(imeout)` | Executes the `wait_for_and_dismiss_alert` action. |
| `wait_for_angularjs(imeout_secs)` | Waits until the page has no AngularJS requests in flight. Returns at once on a page that does not use AngularJS. Corresponds to Python's `wait_for_angularjs`. |
| `wait_for_any_of_elements_visible(selectors, imeout_secs)` | Wait until any of the provided selectors is visible, then return it. |
| `wait_for_attribute(selector, attribute)` | Waits for the element `selector` picks to have the attribute `attribute`, as Python's `wait_for_attribute(selector, attribute, value=None, by, timeout=None)` does. The keywords are |
| `wait_for_attribute_not_present(selector, attribute)` | Waits until the element `selector` picks no longer has the attribute `attribute` (with the value `crate::api::misc_calls::WaitForAttribute::value` names, if one is given), as Pytho |
| `wait_for_element_not_present(selector, imeout_secs)` | Waits up to `timeout_secs` for `css` to leave the DOM. |
| `wait_for_element_visible_default(selector)` | Waits up to the configured default timeout for `css` to become visible. |
| `wait_for_exact_text_not_visible(ext, selector, imeout_secs)` | Waits up to `timeout_secs` for exact `text` to not be the visible text of `css`. The text comes first and the selector second, as in Python's `wait_for_exact_text_not_visible(text, |
| `wait_for_exact_text_visible(ext, selector, imeout_secs)` | Waits up to `timeout_secs` for the element at `selector` to be displayed with exactly `text` as its text. The text comes first and the selector second, as in Python's `wait_for_exa |
| `wait_for_link_text(ext, imeout_secs)` | Waits up to `timeout_secs` for a link with exact `text`, and returns it. |
| `wait_for_link_text_present(ext, imeout_secs)` | Waits up to `timeout_secs` for a link with exact `text` to be present. |
| `wait_for_link_text_visible(ext, imeout_secs)` | Waits up to `timeout_secs` for a link with exact `text` to be visible. |
| `wait_for_non_empty_text(selector, imeout_secs)` | Waits up to `timeout_secs` for `css` to contain non-empty visible text. |
| `wait_for_non_empty_text_visible(selector, imeout_secs)` | Alias for `wait_for_non_empty_text`. |
| `wait_for_partial_link_text(ext, imeout_secs)` | Waits up to `timeout_secs` for a link containing `text`, and returns it. |
| `wait_for_partial_link_text_present(ext, imeout_secs)` | Waits up to `timeout_secs` for a link containing `text` to be present. |
| `wait_for_query_selector(selector, imeout_secs)` | Waits up to `timeout_secs` for `css` to be in the DOM. The same as `wait_for_element_present`, as in Python. |
| `wait_for_selector(selector, imeout_secs)` | Alias for `wait_for_element_visible`. |

</Accordion>
<Accordion title="DOM, queries, links, and shadow DOM (43 methods)">

| Method | Description |
|---|---|
| `add_meta_tag(name, content)` | Injects a `<meta>` tag into `<head>`. |
| `click_link(ext)` | Clicks the first `<a>` element whose full visible text equals `text`. |
| `click_partial_link(ext)` | Clicks the first `<a>` element whose visible text contains `text`. |
| `convert_to_css_selector(selector)` | Converts any kind of selector to CSS, for the jQuery and JavaScript helpers that need a CSS selector. Corresponds to Python's `convert_to_css_selector(selector, by)`, with the stra |
| `element_at_x_y(x, y)` | Returns the element at the given viewport coordinates, or `None` if there is none. The `Element` is called `element at (x, y)`, which its `Display` and a `ErrorKind::StaleElement`  |
| `find_exact_text(ext, selector)` | Waits up to the default timeout (`set_timeout`) for the element at `selector` to be displayed with exactly `text` as its text (ignoring whitespace at the ends), and returns it. The |
| `find_link_text(ext)` | Returns the first `<a>` element whose full visible text equals `text`, if any. |
| `find_non_empty_text(selector)` | Waits up to the default timeout (`set_timeout`) for the element at `selector` to be displayed with text that is not blank, and returns it. Corresponds to Python's `find_non_empty_t |
| `find_partial_link_text(ext)` | Returns the first `<a>` element whose visible text contains `text`, if any. |
| `find_visible_elements(selector)` | Returns all currently visible elements matching `css`. |
| `hide_elements(selector)` | Hides all elements matching `css`. |
| `href_from_link_text(ext)` | Returns the `href` of the first link with exact `text`. |
| `is_attribute_present(selector, attribute)` | Returns true if the element at `selector` has the attribute `attribute`. |
| `is_displayed(selector)` | Executes the `is_displayed` action. |
| `is_downloaded_file_regex_present(regex)` | Returns true if any downloaded file matches `regex`. |
| `is_element_clickable(selector)` | Return whether the element is clickable (visible and enabled). |
| `is_element_in_an_iframe(selector)` | Returns true if `css` is not in this document but is inside an `<iframe>` or `<frame>` of it, at any depth. |
| `is_exact_text_visible(ext, selector)` | Return whether `text` exactly matches the visible text of the element. |
| `is_link_text_present(ext)` | Returns true if a link with exact `text` is in the DOM, visible or not. |
| `is_non_empty_text_visible(selector)` | Return whether the element has any non-empty visible text. The text of an `<input>` or a `<textarea>` is its value, as in Python. |
| `is_partial_link_text_present(ext)` | Returns true if a link containing `text` is in the DOM, visible or not. |
| `is_recording()` | Returns `true` when `start_recording` is active. |
| `is_shadow_selector(selector)` | Returns true if the selector crosses a shadow root: it has the `::shadow` combinator followed by white space, as Python's `"::shadow " in selector` says. |
| `is_valid_url(rl)` | Returns true if `url` is one Python SeleniumBase's `is_valid_url` accepts: `http(s)://` with a host name, `localhost` or an IPv4 address, or an `about:`, `blob:`, `chrome:`, `data: |
| `jq_format(code)` | Escapes `code` so it can sit inside a single-quoted JavaScript string. Corresponds to Python's `jq_format`. |
| `link_attribute(ext, attribute)` | Returns the `attribute` of the first link with exact `text`. |
| `link_text_attribute(ext, attribute)` | Alias for `link_attribute`. |
| `open_html_file(path)` | Alias for `load_html_file`. |
| `partial_link_text_attribute(ext, attribute)` | Returns the `attribute` of the first link containing `text`. |
| `remove_attributes(selector, attribute)` | Removes `attribute` from all elements matching `css`. |
| `remove_elements(selector)` | Removes all elements matching `css` from the DOM. |
| `set_attribute_all(selector, attribute, value)` | Alias for `set_attributes`. |
| `set_attributes(selector, attribute, value)` | Sets `attribute=value` on all elements matching `css`. |
| `set_content_to_default_content()` | Same as `set_content_to_default`. |
| `set_content_to_parent_frame()` | Same as `set_content_to_parent`. |
| `set_text_content(selector, ext)` | Sets the text of `css`: the `value` of an `<input>` or `<textarea>`, the `textContent` of any other element. The same as `set_text`, as it is in Python. |
| `shadow_click(selector)` | Clicks an element inside one or more shadow roots, once it can be clicked. The same as `click`, which reads the same selectors, for a case that is only borrowed. |
| `shadow_get_attribute(selector, attribute)` | Returns an attribute value of an element inside shadow roots, once the element is in the page: the attribute if the element has it, else the DOM property of that name, as `attribut |
| `shadow_get_text(selector)` | Returns the text of an element inside shadow roots, as the browser shows it, once the element is displayed. A container that only slots its content gives the text of the slotted no |
| `shadow_type(selector, ext)` | Types text into an element inside one or more shadow roots, once it is displayed, after clearing it. The same as `type_text`, for a case that is only borrowed. |
| `show_elements(selector)` | Shows all elements matching `css`. |
| `text_content(selector)` | Return the inner text of the element. |
| `text_of_element(selector)` | Alias for `text`. |

</Accordion>
<Accordion title="Interaction, mouse, and JavaScript libraries (52 methods)">

| Method | Description |
|---|---|
| `activate_demo_mode()` | Turns demo mode on: from now on every action highlights its element, pauses afterwards, and the assertions announce themselves. Corresponds to Python's `activate_demo_mode()`, and  |
| `activate_design_mode()` | Activates design mode, making the page content editable. |
| `activate_jquery()` | Injects jQuery from a CDN into the current page. |
| `activate_jquery_confirm()` | Injects the jquery-confirm CSS and JS from a CDN, after jQuery, which it needs. |
| `cdp_select_option_by_text(selector, ext)` | Selects the `<option>` with matching visible text. |
| `cdp_select_option_by_value(selector, value)` | Selects the `<option>` with the given value. |
| `cdp_type(selector, ext)` | Focuses the element matching `selector`, clears it, and types `text`. |
| `click_link_text(link_text)` | Executes the `click_link_text` action. |
| `contextmenu_click(selector)` | Alias for `context_click`. |
| `dblclick(selector)` | Alias for `double_click`. |
| `deactivate_demo_mode()` | Turns demo mode off. Corresponds to Python's `deactivate_demo_mode()`. |
| `deactivate_design_mode()` | Deactivates design mode. |
| `demo_pauses()` | The pauses that demo mode and slow mode have made so far, oldest first, so a test can say which actions paused, and how, without timing them. A pause is listed when the mode is on, |
| `gui_click_and_hold(x, y)` | Press the left mouse button at `(x, y)` without releasing it. The held coordinates are tracked so `gui_release` can resume the position before releasing. |
| `gui_click_with_offset(selector, x, y)` | Move the mouse to the center of the element matching `css` plus an offset and click. |
| `gui_hover_and_click(selector)` | Move the mouse to the center of the element matching `css` and click it. |
| `gui_hover_element(selector)` | Move the mouse to the center of the element matching `css`. |
| `gui_hover_x_y(x, y)` | Move the mouse to absolute screen coordinates `(x, y)`. |
| `highlight_elements(selector)` | Highlights every visible element `selector` matches, one after the other. Corresponds to Python's `highlight_elements(selector, loops=None, scroll=True, limit=0)`; `limit` 0 is all |
| `highlight_update_text(selector, ext)` | Highlights the field `selector` picks, then replaces its text with `text`. Corresponds to Python's `highlight_update_text(selector, text, loops=3, scroll=True, timeout=None)`. |
| `hover_element(selector)` | Alias for `hover`. |
| `hover_on_element(selector)` | Alias for `hover`. |
| `hover_over_element(selector)` | Alias for `hover`. |
| `jqc_button_input(essage, buttons)` | Pops up a jquery-confirm box with `buttons` and returns the text of the button that was clicked, as Python's `get_jqc_button_input(message, buttons, options=None)` does. |
| `jqc_defaults()` | The theme, border colour and width the next jquery-confirm dialogs use. |
| `jqc_form_inputs(essage, buttons)` | Pops up a jquery-confirm box with an input and buttons and returns the text typed and the text of the button clicked, as Python's `get_jqc_form_inputs(message, buttons, options=Non |
| `jqc_text_input(essage)` | Pops up a jquery-confirm box with one input and returns the text submitted, as Python's `get_jqc_text_input(message, button=None, options=None)` does. Enter submits. |
| `jquery_click_all(selector)` | Clicks every element matching `css` via JavaScript. |
| `jquery_type(selector, ext)` | Sets the value of every element matching `css` to `text`. |
| `jquery_update_text(selector, ext)` | Updates the visible text of every element matching `css`. |
| `js_click_if_visible(selector)` | Clicks the element with a script, only if it is visible. Does nothing otherwise. Corresponds to Python's `js_click_if_visible`. |
| `js_update_text(selector, ext)` | Updates the value of every element matching `css` to `text`. |
| `nested_click(parent_selector, selector)` | Clicks the first `css` match inside the first `parent_css` match. |
| `post_message_and_highlight(essage, selector)` | Scrolls to the element `selector` picks, flashes it green, shows `message` as a Messenger success message (HTML, as in Python) and waits until it has gone. Corresponds to Python's  |
| `r#type(selector, ext)` | Types text into an input field (clearing it first). Alias for `type_text` matching Python SeleniumBase `type(selector, text)`. |
| `reset_jqc_theme()` | Resets the jquery-confirm theme, border colour and width to the factory defaults: `bootstrap`, `blue` and `38%` (`JqcDefaults::default`). Python's `reset_jqc_theme` never does this |
| `scroll_by_x(delta_x)` | Scrolls horizontally by `delta_x` pixels. |
| `scroll_to_element(selector)` | Alias for `scroll_into_view`. |
| `scroll_to_x(x)` | Scrolls the page to the horizontal position `x`. |
| `scroll_to_xy(x, y)` | Scrolls the page to the position `(x, y)`. |
| `scroll_to_y(y)` | Scrolls the page to the vertical position `y`. |
| `select_all(selector)` | Returns all elements matching `css`, as Python's `select_all` does: there it is another name for `find_elements`. To select every option of a multi-select, use `select_all_options` |
| `select_all_options(selector)` | Selects all `<option>` elements in the `<select>` at `css`. |
| `select_if_unselected(selector)` | Selects the `<option>` at `css` only if it is not already selected. |
| `set_introjs_colors(heme_color, hover_color)` | Sets the colours of the buttons of IntroJS tours, as Python's `set_introjs_colors(theme_color, hover_color)`: the colour of the buttons, and the colour of a button under the mouse, |
| `set_jqc_theme(heme, color, width)` | Sets the theme, and the border colour and the width when they are given, that the next jquery-confirm dialogs use, as Python's `set_jqc_theme(theme, color=None, width=None)` does. |
| `set_messenger_color(color)` | Recolors Messenger messages: sets their background to the CSS colour `color`. This is what `set_messenger_theme(color)` did before that method took Python's arguments. |
| `slow_scroll_to(selector)` | Scrolls to the element at `selector` with smooth behavior. |
| `slow_scroll_to_element(selector)` | Alias for `slow_scroll_to`. |
| `uc_gui_click_captcha()` | Solves or clicks an interactive challenge / CAPTCHA (such as Cloudflare Turnstile). |
| `unselect_all(selector)` | Unselects all `<option>` elements in the `<select>` at `css`. |
| `unselect_if_selected(selector)` | Unselects the `<option>` at `css` only if it is already selected. |

</Accordion>
<Accordion title="CDP, UC, and native GUI helpers (23 methods)">

| Method | Description |
|---|---|
| `cdp_evaluate(expression)` | Evaluates `expression` in the page context via CDP `Runtime.evaluate`. |
| `cdp_find_all(selector)` | Finds all elements matching `selector` by running `document.querySelectorAll` in the page through `Runtime.evaluate` and `Runtime.getProperties`, in document order. The `DOM` proto |
| `cdp_find_element(selector)` | Finds the first element matching `selector` by running `document.querySelector` in the page through `Runtime.evaluate`. The `DOM` protocol domain is never switched on, because a pa |
| `cdp_get_attribute(selector, attribute)` | Returns the named HTML attribute of the first matching element. |
| `cdp_get_property(selector, property)` | Returns the named DOM property of the first matching element. |
| `cdp_get_text(selector)` | Returns the text of the first element matching `selector`: an input's or a textarea's value, as Python's `sb.cdp.get_text` gives it, else the rendered text. |
| `cdp_get_title()` | Returns the current page title via CDP. |
| `cdp_get_url()` | Returns the current page URL via CDP. |
| `cdp_go_back()` | Navigates back in browser history via CDP. |
| `cdp_go_forward()` | Navigates forward in browser history via CDP. |
| `cdp_open(rl)` | Navigates to `url` using CDP `Page.navigate`. |
| `cdp_refresh()` | Reloads the current page via CDP. |
| `cdp_screenshot(path)` | Captures a PNG screenshot via CDP and writes it to `path`. |
| `execute_cdp_cmd(command, params)` | Executes a CDP command with the given parameters. |
| `gui_drag_and_drop(source_selector, arget_selector)` | Drag the center of `source_css` to the center of `target_css`. |
| `gui_drag_and_drop_points(from_x, from_y, o_x, o_y)` | Drag the mouse from one screen point to another. |
| `gui_element_center(selector)` | The centre of the element in screen coordinates. Corresponds to Python's `get_gui_element_center`; see `gui_element_rect`. |
| `gui_element_rect(selector)` | The element's rectangle in screen coordinates, as a desktop automation tool such as `enigo` needs it. Corresponds to Python's `get_gui_element_rect`. |
| `gui_move_to_element(selector)` | Move the mouse to the center of the element matching `css`. |
| `gui_release()` | Release the left mouse button, moving back to the last held coordinates if a prior `gui_click_and_hold` call was made. |
| `save_teardown_screenshot()` | Saves a screenshot to the log folder of the running test (as `save_screenshot_to_logs` does) for a failed test's report. Corresponds to Python's `save_teardown_screenshot`. |
| `uc_gui_press_keys(keys)` | UC alias for `gui_press_keys`. |
| `uc_open_with_tab(rl)` | Opens a URL in a new tab in UC (undetected) mode. Alias for `open_new_tab_url` matching Python SeleniumBase `uc_open_with_tab(url)`. |

</Accordion>
<Accordion title="Downloads, files, PDF, and media (18 methods)">

| Method | Description |
|---|---|
| `append_data_to_file(data, filename)` | Appends `data` to `filename` in the logs directory. |
| `browser_downloads_folder()` | Resolves the local filesystem directory where downloaded files are placed for this session. |
| `choose_file_dialog(itle)` | Opens a native file chooser dialog. |
| `configured_locale()` | Returns the locale the browser was configured with, if one was. |
| `create_folder(name)` | Creates a folder in the logs directory. |
| `data_from_downloaded_file(filename)` | Reads the contents of `filename` from the downloads folder. |
| `delete_downloaded_file(filename)` | Deletes `filename` from the downloads folder. |
| `delete_downloaded_file_if_present(filename)` | Deletes `filename` from the downloads folder if it exists. |
| `file_data(filename)` | Reads the contents of a file from the logs directory. |
| `fullscreen_window()` | Full-screens the browser window. |
| `path_of_downloaded_file(filename)` | Returns the full path of `filename` inside the downloads folder. |
| `save_as_pdf(filename)` | Alias for `print_to_pdf`. |
| `save_as_pdf_to_logs(filename)` | Saves the current page as a PDF into the log folder of the running test. The folder is the one `save_screenshot_to_logs` writes to. A file of the same name is replaced. |
| `save_element_as_image_file(selector, filename)` | Saves a screenshot of `css` to the logs directory. |
| `save_file_dialog(itle, default_name)` | Opens a native save-file dialog. |
| `screen_height()` | Returns the screen height via JavaScript. |
| `screen_width()` | Returns the screen width via JavaScript. |
| `show_file_choosers()` | Ensures hidden file inputs are visible for automation. |

</Accordion>
<Accordion title="Cookies, storage, windows, and lifecycle (38 methods)">

| Method | Description |
|---|---|
| `add_cookies(cookies, String>)` | Adds multiple cookies from a map of name/value pairs. |
| `all_window_handles()` | Returns all open window/tab handles. |
| `apply_plugins_to_window()` | Gives the window the session is on the packages and `on_page_created` of its browser plugins (feature `plugins`, `BrowserConfigBuilder::plugins`). |
| `bring_active_window_to_front()` | Brings the active browser window to the front. To raise one element above the others, see `bring_to_front`. |
| `browser_version()` | Returns the browser product string (e.g. "Chrome/126.0.0"). |
| `chrome_version()` | The browser's version number, such as `126.0.6478.126`, without the product name that `browser_version` keeps. Corresponds to Python's `get_chrome_version`. |
| `chromium_driver_version()` | Alias for `chromedriver_version`. |
| `chromium_version()` | The browser's major version, such as `126`. Corresponds to Python's `get_chromium_version`. |
| `clear_all_cookies()` | Deletes all cookies for the current domain. |
| `cookie_string()` | Returns the cookies of the current page formatted as a single `name=value; ...` string, the form of a `Cookie` request header. |
| `delete_cookie(name)` | Executes the `delete_cookie` action. |
| `delete_local_storage()` | Clears all local storage. |
| `delete_session_storage()` | Clears all session storage. |
| `esc_end()` | Whether pressing ESC in the browser ends the test (`BrowserConfigBuilder::esc_end`). |
| `go_to(rl)` | Alias of `open` (Python parity). |
| `goto_start_page()` | Opens the configured start page if one exists, otherwise `about:blank`. |
| `open_start_page()` | Opens the configured start page if one exists, otherwise `about:blank`. |
| `qa_session()` | Returns a reference to the current QA session if one exists. |
| `recorder_session()` | Returns the current recording window as a `RecorderSession`, ready to be serialized to JSON/YAML or replayed. |
| `reload_page()` | Alias of `refresh` (Python parity). |
| `remove_session_storage_item(key)` | Removes `key` from the page's `sessionStorage`. |
| `save_page_source_to_logs()` | Saves the page source in the log folder of the running test and returns its path. |
| `session_id()` | The WebDriver session id of the active browser (Python's `self.driver.session_id`), or `None` without a session. Tests that reuse a browser see the same id. |
| `session_storage_items()` | Every key of the page's `sessionStorage` with its value. |
| `session_storage_keys()` | The keys in the page's `sessionStorage`. |
| `set_run_settings(settings)` | Replaces the run-wide settings: demo and slow mode, how long messages last, whether the JavaScript waits are skipped, whether `sleep` is recorded, whether `check_window` resets its |
| `set_test_name(name)` | Names the test this case runs. `check_window` keeps its baselines in `visual_baseline/<name>`, so tests of the same function name in different modules or files, and tests that do n |
| `start_qa_session(itle)` | Starts a new MasterQA verification session. |
| `stop_recording()` | Returns the actions captured since `start_recording`. |
| `switch_to_default_tab()` | Switches focus to the first tab/window. |
| `switch_to_newest_tab()` | Switches focus to the most recently opened tab/window. |
| `switch_to_tab(index)` | Switches focus to the tab/window with index `index` (0-based). |
| `var1()` | The first free variable of the run (`--var1`, `SB_VAR1`). |
| `var2()` | The second free variable of the run (`--var2`, `SB_VAR2`). |
| `var3()` | The third free variable of the run (`--var3`, `SB_VAR3`). |
| `visit(rl)` | Alias of `open` (Python parity). |
| `visit_url(rl)` | Alias of `open` (Python parity). |
| `with_session(config, session)` | Creates a `BaseCase` from an existing browser session. Used internally for reconnecting and for test-only construction. |

</Accordion>
<Accordion title="MasterQA, charts, presentations, dialogs, and recorder (29 methods)">

| Method | Description |
|---|---|
| `add_slide(content)` | Adds a slide to a presentation, as Python's `add_slide(content, image, code, iframe, content2, notes, transition, name)`. `content` is HTML. |
| `append_data_to_logs(data)` | Appends `data` to `sb_<seconds>.log` in the log folder of the running test. The folder is the one `save_screenshot_to_logs` writes to. |
| `begin_presentation()` | Shows a presentation in the browser and waits until it ends, as Python's `begin_presentation(name, filename, show_notes, interval)`: it saves the presentation with an empty last sl |
| `create_area_chart()` | Starts an area chart, which is a line chart with the area below the line filled. It takes the keyword arguments of `create_line_chart`. |
| `create_column_chart()` | Starts a column chart, whose columns are vertical. It takes the keyword arguments of `create_pie_chart`. |
| `create_line_chart()` | Starts a line chart. It takes the keyword arguments of `create_pie_chart` and `.zero(true)`, which makes the value axis begin at zero. |
| `enter_totp_code(selector, secret)` | Generates a TOTP code for `secret`, types it into `css` and presses Enter, as Python's `enter_mfa_code(selector, totp_key)` does (it types the code followed by a newline). |
| `extract_chart()` | Returns the HTML of a chart, as Python's `extract_chart(chart_name)`, to put on a page of your own or on a slide: `.chart_name(..)` picks the chart. It starts with the `<script src |
| `google_auth_code(secret)` | Alias for `totp_code` (Google Authenticator uses standard TOTP). |
| `google_auth_password(otp_key)` | Alias for `totp_code`: Python's `get_google_auth_password(totp_key)` is the same call as its `get_mfa_code`. |
| `inspect_html()` | Inspects the current page source for common HTML issues. |
| `internalize_links()` | Converts all links on the page to use the current origin. |
| `local_storage_items()` | Every key of the page's `localStorage` with its value. |
| `local_storage_keys()` | The keys in the page's `localStorage`. |
| `manual_verify(question)` | Prompts the user for a manual verification step and records it in the active QA session. |
| `page_title()` | Alias for `title`. |
| `qa_all_passed()` | Returns `true` if the active MasterQA session exists and every check passed. |
| `rec_sb_cdp()` | Whether recordings are written as pure CDP code (`BrowserConfigBuilder::recording_sb_cdp`). |
| `recorder_mode()` | Whether Recorder Mode is on: asked for by the configuration (`BrowserConfigBuilder::recorder_mode`, `--rec`), or switched on by `activate_recorder`. |
| `replay_actions(actions)` | Replays a list of recorded actions against this test case. |
| `save_data_to_logs(data)` | Saves `data` to `sb_<seconds>.log` in the log folder of the running test. The folder is the one `save_screenshot_to_logs` writes to. |
| `save_qa_report()` | Saves the active QA session (`start_qa_session`, or the one `manual_verify` starts) as a Markdown test-case report in the logs folder, and returns the path of the file. To choose t |
| `save_qa_report_to(path)` | Saves the active QA session as a Markdown report in the file `path`, and returns it. |
| `set_recording_output(arget)` | `set_recording_target` with a whole `RecordingTarget`, so the recording can go to another folder than `recordings`. |
| `show_confirm(itle, essage)` | Displays a native yes/no confirmation dialog and returns the choice. |
| `show_message(itle, essage)` | Displays a native message dialog. |
| `show_prompt(itle, essage, default)` | Displays a native prompt dialog and returns the user's input. |
| `somebody_watching()` | Makes the case behave as if somebody watches the browser even when it is headless or on a virtual display, so a test can run the dialogs that wait for a person (`jqc_button_input`  |
| `stop_recording_console_logs()` | Stops capturing console logs. |

</Accordion>
</AccordionGroup>
