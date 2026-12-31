#!/usr/bin/env python3
# /// script
# requires-python = ">=3.12"
# dependencies = [
#   "boltons>=25.0.0",
#   "click>=8.1.0",
#   "plumbum>=1.9.0",
#   "typer>=0.15.0",
# ]
# ///
"""Keep the layout trees of the docs in one place.

Two things were copied by hand onto many pages and drifted apart:

1. The tree component. Thirteen pages began with the same seven `export const`
   definitions (`LayoutTree`, `LayoutRow`, `LayoutFolderIcon`, `LayoutFileIcon`,
   `LayoutDir`, `layoutIconColor`, `LayoutFile`). The one copy that counts is
   `tools/layout_tree/component.mdx`; each page keeps a copy of it between
   `{/* layout-tree-component:start */}` and `{/* layout-tree-component:end */}`.
   Docs7 has a native `<Tree>`, but it takes no note per row, and the trees of
   these pages rest on their notes, so the pages keep their own component.
2. The tree of the repository (`src/`, `crates/`, `docs/`, ...). `LAYOUT` below
   is its one description. It is checked against the files git tracks, so it
   cannot name a path that is gone or leave out a new folder of `src/` or
   `crates/`. It is written between `{/* layout-tree:start */}` and
   `{/* layout-tree:end */}` on the Docs7 pages (a `<LayoutTree>`), and between
   `<!-- layout-tree:start -->` and `<!-- layout-tree:end -->` in a plain
   Markdown file such as CONTRIBUTING.md (a text tree). A start marker may name
   a folder (`{/* layout-tree:start src/api */}`): that block is the tree of
   that folder, including the rows marked detail, which the repository-wide
   tree leaves out. Folders marked `open` are expanded in both; the text tree
   shows no row of a folder that is shut.

Usage, from the repository root (`mise run layout-tree` runs the first line):

    python3 -I tools/docs_layout_tree.py            write every page again
    python3 -I tools/docs_layout_tree.py --check    change nothing; list what differs
    python3 -I tools/docs_layout_tree.py --adopt docs/page.mdx ...
                                                    wrap a page's unmarked component copy
    python3 -I tools/docs_layout_tree.py --print mdx|md|component

`mise run mdx` (tools/mdx-check/check.mjs) runs `--print` and compares every page with it.
Only the standard library is used.
"""

from __future__ import annotations

import os
import re
import sys
from dataclasses import dataclass, field
from pathlib import Path
from typing import Annotated

import click
import typer
from boltons.fileutils import atomic_save
from plumbum import ProcessExecutionError, local

ROOT = Path(__file__).resolve().parent.parent
COMPONENT_FILE = ROOT / "tools" / "layout_tree" / "component.mdx"

COMPONENT_MARKERS = (
    "{/* layout-tree-component:start */}",
    "{/* layout-tree-component:end */}",
)
MDX_TREE_MARKERS = ("{/* layout-tree:start */}", "{/* layout-tree:end */}")
MD_TREE_MARKERS = ("<!-- layout-tree:start -->", "<!-- layout-tree:end -->")
MDX_TREE_START = re.compile(r"\{/\* layout-tree:start(?:[ \t]+(\S+))?[ \t]*\*/\}")
MD_TREE_START = re.compile(r"<!-- layout-tree:start(?:[ \t]+(\S+))?[ \t]*-->")

SKIP_DIRS = {
    "node_modules",
    "book",
    "target",
    ".git",
    ".claude",
    ".cursor-plugin",
    ".deslop",
    ".tokensave",
    "agents",
    "skills",
}


@dataclass
class Node:
    name: str
    note: str = ""
    dir: bool = False
    open: bool = False
    highlight: bool = False
    # What must be described among the files git tracks directly under a folder:
    # "none" (nothing), "dirs" (every folder) or "all" (every folder and file).
    check: str = "none"
    # Shown only when this folder is the root of a scoped tree, not in the
    # repository-wide tree. The check still requires the row.
    detail: bool = False
    children: list = field(default_factory=list)


def D(
    name, note="", *children, open=False, highlight=False, check="none", detail=False
):
    """A folder; `children` makes it expandable."""
    return Node(name, note, True, open, highlight, check, detail, list(children))


def F(name, note="", highlight=False, detail=False):
    """A file."""
    return Node(name, note, False, False, highlight, "none", detail, [])


def files(pairs):
    """Files that belong in a module deep dive and not in the repository-wide tree."""
    return [F(name, note, detail=True) for name, note in pairs]


def _file(name, note):
    return F(name, note, detail=True)


def _folder(name, note, *children, check="all"):
    """A folder that appears in a module deep dive and not in the repository-wide tree."""
    return D(name, note, *children, open=True, check=check, detail=True)


def api_detail():
    """The files of src/api, for the module deep dive."""
    impl = _folder(
        "base_case_impls",
        "BaseCase helpers grouped by domain",
        _folder(
            "dom",
            "DOM, navigation, input, and storage helpers",
            _file("base_case_impl_actions.rs", "action chains and input helpers"),
            _file("base_case_impl_alerts.rs", "alerts"),
            _file("base_case_impl_common.rs", "helpers shared by the domain files"),
            _file("base_case_impl_dom.rs", "DOM helpers"),
            _file("base_case_impl_downloads.rs", "downloads"),
            _file("base_case_impl_highlight.rs", "highlighting elements"),
            _file("base_case_impl_links.rs", "links"),
            _file("base_case_impl_media.rs", "media helpers"),
            _file("base_case_impl_mouse.rs", "mouse helpers"),
            _file("base_case_impl_nav.rs", "navigation helpers"),
            _file("base_case_impl_shadow.rs", "shadow DOM helpers"),
            _file("base_case_impl_storage.rs", "cookies and storage"),
            _file("base_case_impl_switching.rs", "window and frame switching"),
            _file("base_case_impl_window.rs", "window helpers"),
        ),
        _folder(
            "engines",
            "Browser, CDP, BiDi, driver, and recorder helpers",
            _file("base_case_impl_addon.rs", "add-on helpers"),
            _file("base_case_impl_bidi.rs", "WebDriver BiDi event streaming"),
            _file("base_case_impl_browser.rs", "browser helpers"),
            _file("base_case_impl_builders.rs", "builder helpers"),
            _file("base_case_impl_cdp_page.rs", "CDP page helpers"),
            _file("base_case_impl_debug.rs", "debug helpers"),
            _file("base_case_impl_drivers.rs", "driver helpers"),
            _file("base_case_impl_esc.rs", "ending a test when ESC is pressed"),
            _file("base_case_impl_evidence.rs", "evidence capture helpers"),
            _file("base_case_impl_rec_cdp.rs", "recorder helpers for CDP"),
            _file("base_case_impl_recorder.rs", "recorder helpers"),
            _file("base_case_impl_replay.rs", "replay helpers"),
            _file("base_case_impl_runtime.rs", "runtime, HAR, and screencast helpers"),
        ),
        _folder(
            "features",
            "Charts, tours, presentations, GUI, and parity helpers",
            _file("base_case_impl_charts.rs", "charts"),
            _file("base_case_impl_dialog_inspector.rs", "the dialog inspector"),
            _file("base_case_impl_extra.rs", "extra helpers"),
            _file("base_case_impl_extra_ops.rs", "extra operations"),
            _file("base_case_impl_gui.rs", "GUI helpers"),
            _file(
                "base_case_impl_jslibs.rs", "JavaScript libraries injected into the page"
            ),
            _file("base_case_impl_masterqa.rs", "MasterQA helpers"),
            _file("base_case_impl_misc.rs", "miscellaneous helpers"),
            _file("base_case_impl_parity.rs", "parity helpers"),
            _file("base_case_impl_pdf_html.rs", "PDF and HTML helpers"),
            _file("base_case_impl_presentations.rs", "presentations"),
            _file("base_case_impl_test_data.rs", "test data helpers"),
            _file("base_case_impl_tours.rs", "tours"),
        ),
        _folder(
            "tests",
            "Unit tests of the BaseCase helpers",
            _file("base_case_impl_cdp_tests.rs", "tests of the CDP helpers"),
            _file("base_case_impl_cookie_tests.rs", "tests of the cookie helpers"),
            _file("base_case_impl_demo_tests.rs", "tests of the demo helpers"),
            _file("base_case_impl_driver_tests.rs", "tests of the driver helpers"),
            _file("base_case_impl_element_tests.rs", "tests of the element helpers"),
            _file("base_case_impl_extra_tests.rs", "tests of the extra helpers"),
            _file("base_case_impl_form_tests.rs", "tests of the form helpers"),
            _file("base_case_impl_frame_tests.rs", "tests of the frame helpers"),
            _file("base_case_impl_highlight_tests.rs", "tests of highlighting"),
            _file("base_case_impl_logs_tests.rs", "tests of the log helpers"),
            _file("base_case_impl_misc_calls_tests.rs", "tests of the miscellaneous calls"),
            _file("base_case_impl_mouse_tests.rs", "tests of the mouse helpers"),
            _file(
                "base_case_impl_pure_cdp_tests.rs",
                "tests of BaseCase on a direct CDP attachment",
            ),
            _file("base_case_impl_switch_tests.rs", "tests of window and frame switching"),
            _file("base_case_impl_text_tests.rs", "tests of the text helpers"),
            _file("base_case_impl_traffic_tests.rs", "tests of the traffic helpers"),
        ),
    )
    parts = _folder(
        "base_case_parts",
        "BaseCase action, check, alias, and wait parts",
        _file("actions.rs", "action part helpers"),
        _file("aliases.rs", "method aliases"),
        _file("checks.rs", "assertion and check helpers"),
        _file("storage_waits.rs", "storage and wait helpers"),
    )
    builders = _folder(
        "builders",
        "fluent builders and deferred assertions",
        _file("call.rs", "one call a test makes"),
        _file("deferred.rs", "assertions that run later"),
        _file("deferred_model.rs", "deferred assertion model"),
        _file("demo.rs", "demo mode: highlight an element and pause"),
        _file("demo_helpers.rs", "demo mode helpers"),
        _file("jqc.rs", "jQuery-style helpers"),
        _file("jqc_model.rs", "jQuery-style helper model"),
        _file("messages.rs", "messages shown on the page"),
        _file("misc_calls.rs", "miscellaneous calls"),
        _file("misc_types.rs", "miscellaneous call types"),
        _file("switching.rs", "switching windows and frames"),
        _file("switching_types.rs", "window and frame switching types"),
    )
    engines = _folder(
        "engines",
        "shared engine traits, runner, and WebDriver CDP wrappers",
        _file("cdp_driver.rs", "CdpDriver, the DevTools client used from BaseCase"),
        _file("cdp_page.rs", "CdpPage, one page of that client"),
        _file("chrome_support.rs", "Chrome support helpers"),
        _file("runner.rs", "run_browser_test"),
        _file("traits.rs", "BrowserApi, ElementApi, AssertionApi, ScreenshotApi, and CaptchaApi"),
    )
    helpers = _folder(
        "helpers",
        "BaseCase domain helpers: charts, dialogs, HTML, PDF, tours",
        _file("chart.rs", "charts"),
        _file("dialog.rs", "dialogs"),
        _file("html.rs", "HTML reports and pages"),
        _folder(
            "html_inspector",
            "the HTML inspector",
            _file("mod.rs", "the html_inspector module"),
            _file("rules.rs", "inspection rules"),
            _file("selectors.rs", "inspector selector helpers"),
            _file("tests.rs", "tests of the HTML inspector"),
        ),
        _file("master_qa_model.rs", "MasterQA report model"),
        _file("membership.rs", "membership helpers"),
        _file("page_scripts.rs", "scripts BaseCase runs in the page"),
        _file("pdf.rs", "PDF helpers, feature pdf"),
        _file("plugin_session_tests.rs", "tests of plugin session wiring"),
        _file("presentation.rs", "presentations"),
        _file("reuse_session_tests.rs", "tests of session reuse"),
        _file("run_settings.rs", "the settings of one test run"),
        _folder(
            "tour",
            "tours",
            _file("assets.rs", "embedded tour JS/CSS assets"),
            _file("mod.rs", "the tour module"),
            _file("render.rs", "tour HTML and script rendering"),
            _file("tests.rs", "tests of tours"),
            _file("types.rs", "tour configuration and step types"),
        ),
    )
    master_qa = _folder(
        "master_qa",
        "MasterQA wrapper and reports",
        _file("mod.rs", "MasterQA"),
        _file("report.rs", "the MasterQA report"),
        _file("wrapper.rs", "the MasterQA wrapper"),
        _file("wrapper_tests.rs", "tests of the MasterQA wrapper"),
    )
    recorder = _folder(
        "recorder",
        "the recorder on BaseCase",
        _file("breakpoint.rs", "the interactive recorder breakpoint"),
        _file("mod.rs", "the recorder module"),
        _file("replay.rs", "recorder replay helpers"),
    )
    recording = _folder(
        "recording",
        "the page recorder: state, commands, and code generation",
        _file("breakpoint.rs", "the pause while a person records"),
        _file("cdp.rs", "recording over CDP"),
        _folder(
            "command",
            "the typed recorded commands (RecordedCommand)",
            _file("mod.rs", "command dispatch"),
            _file("model.rs", "RecordedCommand model"),
            _file("parse.rs", "recorded command parser"),
            _file("parts.rs", "command payload parts"),
            _file("tests.rs", "tests of recorded commands"),
        ),
        _file("extras.rs", "extra recorded actions"),
        _file("generate.rs", "turns a recording into a test"),
        _file("mod.rs", "the recording module"),
        _file("model.rs", "the recording model"),
        _file("output.rs", "where a recording is written"),
        _file("process.rs", "processes the recorded actions"),
        _file("raw.rs", "the raw recording"),
        _file("rust_code.rs", "the Rust call each recorded command becomes"),
        _file("state.rs", "the recorder state"),
        _file("tests.rs", "tests of recording"),
        _file("types.rs", "recording types"),
    )
    return [
        _file("base_case.rs", "the BaseCase struct and its constructors"),
        impl,
        parts,
        builders,
        engines,
        helpers,
        master_qa,
        _file("mod.rs", "the api module"),
        recorder,
        recording,
        _file("scenario.rs", "scenarios: several steps in one browser"),
    ]


def browser_detail():
    """The files of src/browser, for the module deep dive."""
    element = _folder(
        "element",
        "Element, the element the WebDriver engine found",
        _file("cdp.rs", "CDP-backed element helpers"),
        _file("mod.rs", "the Element struct and its actions"),
        _file("tests.rs", "tests of Element"),
    )
    plugin_hooks = _folder(
        "plugin_hooks",
        "calls the plugin set from the WebDriver engine",
        _file("conversion_tests.rs", "tests of hook payload conversions"),
        _file("mod.rs", "plugin hook dispatch"),
    )
    ops = _folder(
        "ops",
        "session DOM, wait, page, and navigation operations",
        _file("elements.rs", "finding and using elements"),
        _file("navigation.rs", "opening pages and moving through history"),
        _file("page.rs", "the page: title, source, scripts"),
        _file("waits.rs", "waiting for elements and text"),
    )
    return [
        _file("binary_async.rs", "async Tokio wrappers for binary discovery"),
        _file("chrome_for_testing.rs", "Chrome for Testing builds"),
        _file("chromium_snapshots.rs", "Chromium snapshot builds"),
        _file("dialogs.rs", "the JavaScript dialog a direct CDP attachment has open"),
        _file(
            "download_progress.rs",
            "progress bars for downloads, quiet when not on a terminal",
        ),
        _file("downloader.rs", "downloading a browser or a driver"),
        _file("driver_install.rs", "installs geckodriver and msedgedriver"),
        element,
        _file("launcher.rs", "chromedriver discovery, startup and StealthOptions"),
        _file("mod.rs", "the browser module"),
        plugin_hooks,
        _file("proxy_auth.rs", "proxy authentication"),
        _file("reuse.rs", "reused sessions and --crumbs"),
        _folder(
            "session",
            "BrowserSession, the WebDriver wrapper and the CDP session cache",
            _file("bidi.rs", "BiDi WebSocket event streaming"),
            _file("bidi_tests.rs", "unit tests for BiDi event streaming"),
            _file("browser_session.rs", "core BrowserSession implementation and state"),
            _file("capabilities.rs", "the capabilities each browser is asked for"),
            _file("cdp.rs", "DevTools commands of the session"),
            _file(
                "connect.rs",
                "starting a session, a leased one, or a direct CDP attachment",
            ),
            _file("emulation.rs", "the ad block and the phone emulation"),
            _file("entry.rs", "session launch entry point"),
            _file(
                "launch.rs", "the driver, the browser program and the virtual screen"
            ),
            _file("lifecycle.rs", "reconnect, quit and the cleanup on drop"),
            _file(
                "loopback_http.rs",
                "pooled HTTP/1.1 keep-alive transport for loopback WebDriver endpoints",
            ),
            _file("mod.rs", "the BrowserSession struct and its accessors"),
            ops,
            _file("plugins.rs", "browser plugins (feature plugins)"),
            _file(
                "pure_cdp.rs",
                "windows, frames, cookies and the scope of a direct CDP attachment",
            ),
        ),
        _file("shadow_find.rs", "finding elements in a shadow root"),
    ]


def ext_detail():
    """The files of src/ext, extension layers outside the core browser engine."""
    return [
        _folder(
            "plugin_host",
            "resolves plugin names to a PluginSet (feature plugins)",
            _file("mod.rs", "the plugin_host module"),
            _file("task.rs", "plugin task execution"),
            _file("test_hooks.rs", "plugin test hooks"),
        ),
        _folder(
            "plugins",
            "reporting and logging plugins",
            _file("driver_manager.rs", "driver manager plugin"),
            _file("mod.rs", "the plugins module"),
            _file("observer.rs", "observer plugin"),
            _file("page_source.rs", "page source plugin"),
            _file("reports.rs", "reporting plugin"),
            _file("screen_shots.rs", "screenshot plugin"),
        ),
        _folder(
            "undetected",
            "undetected-Chrome launch helpers, binary patching and detached processes",
            _file("dprocess.rs", "detached chromedriver and browser processes"),
            _file("mod.rs", "the undetected module"),
            _folder(
                "patcher",
                "ChromedriverPatcher, ChromeBinaryPatcher, and EnginePatch",
                _file("binary.rs", "Chrome binary patcher"),
                _file("mod.rs", "chromedriver patcher and module root"),
                _file("tests.rs", "tests of binary patching"),
            ),
            _file("uc.rs", "undetected-chromedriver mode"),
        ),
    ]


def foundation_detail():
    """The files of src/foundation, shared base types, errors, core reports, and storage."""
    return [
        _file(
            "artifacts.rs",
            "where the files of a test run go (latest_logs) and how they are named",
        ),
        _folder(
            "base",
            "shared browser options, platform helpers, selectors, and plugin runtime",
            _folder("config", "base configuration types", check="none"),
            _folder(
                "helpers",
                "geometry, HTML, keys, shadow DOM, URLs, and bundled extensions",
                check="none",
            ),
            _folder(
                "options",
                "typed browser, proxy, network, and engine launch options",
                check="none",
            ),
            _folder(
                "platform",
                "binary discovery, driver access, virtual display, and password prompts",
                check="none",
            ),
            _folder(
                "plugin_runtime",
                "plugin runtime guards, timers, and host conversions",
                check="none",
            ),
            _folder(
                "selectors", "CSS-to-XPath and selector normalization", check="none"
            ),
            _folder(
                "settings_types",
                "ad-block lists, plugin settings, run and test settings",
                check="none",
            ),
            _folder(
                "types",
                "env reading, browser kinds, net, and Python literals",
                check="none",
            ),
            check="dirs",
        ),
        _folder(
            "common",
            "graceful shutdown, encryption, obfuscation, test ids, the sbdb debug prompt, optional profiling",
            _folder(
                "debug_prompt",
                "interactive sbdb debugger commands and TUI",
                check="none",
            ),
            check="dirs",
        ),
        _file("cookie.rs", "Cookie and SameSite, the one cookie type of both engines"),
        _folder(
            "core",
            "test result records and the Allure, JUnit and dashboard writers",
            _folder("test_run", "test run state and recorder helpers", check="none"),
            check="dirs",
        ),
        _folder(
            "error",
            "SeleniumBaseError: ErrorKind, hints, remediation, formatting",
            check="none",
        ),
        _folder(
            "js_code",
            "building blocks for the JavaScript the crate sends to a page",
            check="none",
        ),
        _file("json.rs", "JSON values and json!, under this crate's name"),
        _file("macros.rs", "convenience macros for tests, such as sb_test!"),
        _folder(
            "resources",
            "files the crate manages on disk, such as downloaded browser drivers",
            check="none",
        ),
        _folder(
            "storage", "ResultStore and ProfileVault (feature turso)", check="none"
        ),
        _folder("tracing_util", "tracing initialization helpers", check="none"),
        _file(
            "visual.rs",
            "feature visual: VisualBaseline, screenshot baselines compared by SSIM",
        ),
    ]


def sb_cdp_detail():
    """The subdirectories and top-level files of src/sb_cdp."""
    return [
        _folder(
            "accessibility",
            "axe-core WCAG accessibility audits and assertions",
            check="none",
        ),
        _folder(
            "actions",
            "input, expect, inject, intercept, messenger, breakpoint",
            check="none",
        ),
        _folder("browser", "Browser lifecycle and state", check="none"),
        _folder(
            "captcha",
            "captcha detection, solving, scripts, and GUI triggers",
            check="none",
        ),
        _folder(
            "dom",
            "handles (Browser, BrowserContext, Page, Locator), locator_core, resilient locators",
            check="none",
        ),
        _file("frames.rs", "iframe and shadow-DOM traversal helpers"),
        _folder("har", "HAR recording and streaming", check="none"),
        _folder(
            "hooks", "plugin hooks and network interception adapters", check="none"
        ),
        _folder("human", "humanized mouse and keyboard timing", check="none"),
        _folder(
            "launch",
            "Chrome launch options, switches, layers, and bridge",
            check="none",
        ),
        _file("mod.rs", "the sb_cdp module root and public re-exports"),
        _folder(
            "proto",
            "CDP client, channel, core state handles, mock, and helper.js",
            check="none",
        ),
        _folder(
            "session",
            "BrowserContext, cookies/storage state, downloads, pool, WebRTC",
            check="none",
        ),
        _folder(
            "tabs",
            "tab discovery, navigation ops, PageHandle, and tab tests",
            check="none",
        ),
        _folder("trace", "execution trace capture and viewer assets", check="none"),
    ]


def evasion_detail():
    """The files of fingerprint/JS helpers, for the module deep dive."""
    fingerprint = _folder(
        "fingerprint",
        "parts of fingerprint.rs",
        _file("compare.rs", "compares two fingerprints"),
        _file("consistency.rs", "the rules behind CapturedFingerprint::contradictions"),
        _file("file.rs", "reads and writes a fingerprint file"),
        _file("schema.rs", "the fingerprint JSON schema"),
    )
    js = _folder(
        "js",
        "page scripts the evasion layer ships",
        _file("active_css_js.rs", "the active CSS script"),
        _file("best_selector.js", "picks a selector for an element"),
        _file("capture.js", "reads a page fingerprint"),
        _file("capture_js.rs", "the capture script as Rust"),
        _file("mod.rs", "the js module"),
        _file("recorder_js.rs", "the recorder script as Rust"),
    )
    providers = _folder(
        "providers",
        "the evasion registry and the built-in providers",
        _file("builtin.rs", "the built-in providers"),
        _file("config.rs", "provider configuration options"),
        _file("context.rs", "evasion execution context passed to providers"),
        _file("mod.rs", "EvasionRegistry and default_registry"),
        _file("registry.rs", "ordered provider registry implementation"),
    )
    return [
        _file("behavior.rs", "human-like input"),
        _file("capture.rs", "CapturedFingerprint: reading a real browser fingerprint"),
        _file("cdp.rs", "the DevTools wrapper used from WebDriver"),
        _file("dprocess.rs", "detached chromedriver and browser processes"),
        _file("evasions.rs", "launch flags for the evasion layer"),
        fingerprint,
        _file(
            "fingerprint.rs",
            "Fingerprint, one Spoof per setting, ProxyConfig and ClientHints",
        ),
        _file(
            "humanize.rs", "Bezier mouse paths, keystroke timing and the seedable Rng"
        ),
        js,
        _file("mimic.rs", "recorded Build, Machine, Place, and Rendering specimens"),
        _file("mod.rs", "the evasion module"),
        _file("options.rs", "StealthOptions: launch arguments and preferences"),
        _file("patcher.rs", "ChromedriverPatcher and EnginePatch"),
        _file("policy.rs", "StealthPolicy"),
        providers,
        _file(
            "randomize.rs",
            "the tables behind Fingerprint::randomized; the method is the API",
        ),
        _file("reactor.rs", "the background CDP Fetch interceptor"),
        _file("settings.rs", "value types such as ScreenSize and WebGl"),
        _file("spoof.rs", "Spoof, one value and how it is applied"),
        _file("uc.rs", "undetected-chromedriver mode"),
    ]


def profile_payload_detail():
    return [
        _file("mod.rs", "the profile_payloads module"),
        _file(
            "profile.rs",
            "ProfileParams: every JSON field, then to_browser_config and browser",
        ),
    ]


def cli_lib_detail():
    """The files of src/cli, the library half of the command line."""
    bdd = _folder(
        "bdd",
        "Gherkin feature discovery, case plans, and behave options",
        _file("behave_options.rs", "how Python behave options map to sbrs test"),
        _file("case_plans.rs", "case plans"),
        _file("feature_files.rs", "Gherkin feature files"),
        _file("gherkin_outline.rs", "Gherkin outlines"),
        _file("sb_behave_gui.rs", "sbrs bdd"),
        _file("sb_caseplans.rs", "sbrs caseplans"),
    )
    recorder_tui = _folder(
        "recorder_tui",
        "the recorder terminal app",
        _file("mod.rs", "recorder TUI implementation"),
        _file("tests.rs", "tests of the recorder TUI"),
    )
    runner = _folder(
        "runner",
        "test discovery, filtering, execution, and grid runners",
        _file("all_scripts.rs", "the script registry"),
        _file("discovery.rs", "finds tests"),
        _file("run.rs", "runs a selection of tests"),
        _file("run_filter.rs", "the -k and -m filters"),
        _file("run_logs.rs", "logs of a test run"),
        _file("sb_grid.rs", "sbrs grid-hub and grid-node"),
        _file("sb_install.rs", "sbrs install"),
    )
    objectify = _folder(
        "sb_objectify",
        "turns selectors in a Rust test into page-object constants",
        _file("api.rs", "which calls take a selector"),
        _file("edit.rs", "rewrites the test"),
        _file("lexer.rs", "tokenizes a Rust test"),
        _file("model.rs", "the page objects"),
        _file("scan.rs", "finds the selectors"),
        _file("tests.rs", "tests of objectify"),
    )
    tools = _folder(
        "tools",
        "CLI tools: convert, print, recorder, translate, formatting",
        _file("logo_helper.rs", "the logo"),
        _file("rich_helper.rs", "terminal formatting"),
        _file("sb_convert.rs", "sbrs convert"),
        _file("sb_print.rs", "sbrs print"),
        _file("sb_recorder.rs", "sbrs recorder"),
        _file("sb_translate.rs", "sbrs translate"),
    )
    tui = _folder(
        "tui",
        "interactive terminal apps",
        _file("behave_gui_tui.rs", "the sbrs bdd terminal app"),
        _file("caseplans_tui.rs", "the caseplans terminal app"),
        _file("caseplans_tui_tests.rs", "tests of the caseplans terminal app"),
        _file(
            "plugin_scaffold_tui.rs", "interactive TUI wizard for `sbrs-dev plugin new`"
        ),
        _file("sb_commander.rs", "sbrs commander"),
    )
    scripts = _folder(
        "scripts",
        "shared by the binaries, the MCP server and the golden tests",
        bdd,
        _file("mod.rs", "the scripts module"),
        recorder_tui,
        runner,
        _file("sb_mkchart.rs", "sbrs mkchart"),
        _file("sb_mkdir.rs", "sbrs mkdir"),
        _file("sb_mkfile.rs", "sbrs mkfile"),
        _file("sb_mkpres.rs", "sbrs mkpres"),
        objectify,
        _file(
            "sb_objectify.rs",
            "sbrs objectify, extract-objects, inject-objects and revert-objects",
        ),
        tools,
        tui,
    )
    return [
        _file("commands.rs", "what each sbrs command does, with no parser"),
        _file("devtools.rs", "Chrome with an open DevTools endpoint"),
        _file("mod.rs", "the cli module"),
        _folder(
            "plugin_cmd",
            "sbrs plugin list and info, and the check of plugin names",
            _file(
                "mod.rs", "plugin selection, origins, audit, and public entry points"
            ),
            _file("ops.rs", "plugin list, info, option rendering, and task runner"),
            _file("tests.rs", "tests of plugin_cmd"),
        ),
        _file(
            "plugin_manager.rs",
            "user plugin lifecycle manager (install, uninstall, upgrade, search, enable, disable, directory)",
        ),
        _file(
            "plugin_scaffold.rs",
            "plugin scaffolding generator for `sbrs-dev plugin new`",
        ),
        _folder(
            "prompt",
            "the shell prompt line and cached probes",
            _file("cache.rs", "short-lived prompt probe cache"),
            _file("mod.rs", "prompt formatting entry points"),
            _file("probe.rs", "browser and driver version probes for the prompt"),
            _file("tests.rs", "tests of the shell prompt"),
        ),
        _file("scaffold.rs", "sbrs mkdir and mkfile"),
        scripts,
    ]


def utilities_detail():
    parser = _folder(
        "parser",
        "parses Python",
        _file("ast.rs", "Python AST nodes"),
        _file("cursor.rs", "token cursor"),
        _file("mod.rs", "the parser module"),
        _file("tests.rs", "tests of the Python parser"),
    )
    pyconv = _folder(
        "pyconv",
        "converts a Python test into Rust",
        _file("ast.rs", "the Python syntax the converter reads"),
        _file("cdp.rs", "CDP-mode calls"),
        _folder(
            "expr",
            "expressions",
            _file("mod.rs", "expression translation"),
            _file("special_calls.rs", "special Python call translations"),
            _file("tests.rs", "tests of expression translation"),
        ),
        _file("generated.rs", "generated pieces of the converter"),
        _file("helpers.rs", "shared Python converter helpers"),
        _file("mod.rs", "the pyconv module"),
        _file("parse.rs", "the parser"),
        _file("selenium.rs", "Python Selenium and SeleniumBase AST conversion"),
        _file("stmt.rs", "statements"),
        _file("table.rs", "the method table"),
        _file("tests.rs", "tests of the converter"),
        _file("tr.rs", "the translation"),
        _file("units.rs", "units of a converted test"),
    )
    translate = _folder(
        "translate",
        "translates one call",
        _file("context_ops.rs", "translates browser context operations"),
        _file("locator_assert.rs", "translates locator assertions"),
        _file("mod.rs", "the translate module"),
        _file("page_emulation.rs", "translates page emulation calls"),
        _file("page_media_pdf.rs", "translates media, PDF, and screenshot calls"),
        _file(
            "page_network.rs", "translates page network interception and routing calls"
        ),
        _file(
            "page_route.rs", "translates page route continue and static fulfill rules"
        ),
        _file("tables.rs", "translation lookup tables"),
        _file("tests.rs", "tests of call translation"),
    )
    importer = _folder(
        "importer",
        "the Python importer",
        _file("emit.rs", "writes the Rust test"),
        _file("lexer.rs", "tokenizes Python"),
        _file("mod.rs", "the importer module"),
        parser,
        _file("program.rs", "a parsed program"),
        pyconv,
        _file("recorder.rs", "imports a recording"),
        _file("script_import.rs", "ScriptImport, the Rust a script import produced"),
        _file("script_import_options.rs", "ScriptImportOptions, how to import"),
        _file("selector.rs", "selectors in the imported test"),
        _file("tests.rs", "tests of the importer"),
        translate,
    )
    python_importer = _folder(
        "python_importer",
        "imports a Python SeleniumBase test",
        _file("mod.rs", "the python_importer module"),
        _file("tests.rs", "tests of python_importer"),
    )
    return [
        _file("grid_server.rs", "GridProcess: start, state, stop and ended"),
        importer,
        _file("mod.rs", "the utilities module"),
        python_importer,
        _file("retry.rs", "RetryPolicy and RateLimiter"),
        _file("selenium_grid.rs", "Selenium Grid helpers"),
        _file("selenium_ide.rs", "the Selenium IDE parser"),
    ]


def cli_package_detail():
    """Rows of crates/cli/src that the repository-wide tree does not expand."""
    args = _folder(
        "args",
        "argument structs of the sbrs subcommands",
        _file("content.rs", "convert and the content commands"),
        _file("doctor.rs", "sbrs doctor and doctor --fix"),
        _file("generators.rs", "mkdir, mkfile, mkchart, mkpres"),
        _file("install.rs", "sbrs install"),
        _file("language.rs", "the chart and presentation languages"),
        _file("mod.rs", "the args module"),
        _file(
            "objects.rs", "extract-objects, inject-objects, objectify, revert-objects"
        ),
        _file(
            "report.rs",
            "sbrs report finish and, with the turso feature, report history",
        ),
        _file("session.rs", "sbrs session open, list, snapshot, click, fill, eval, close"),
        _file("tools.rs", "the smaller tool commands"),
    )
    commands = _folder(
        "commands",
        "subcommand implementations for sbrs",
        _file("crypto.rs", "sbrs encrypt and decrypt"),
        _folder(
            "drivers",
            "sbrs drivers multi-browser management, aliases, backups, and container configs",
            _file("aliases.rs", "saved driver launch flag aliases"),
            _file("archive.rs", "backup, restore, import, export, and clone"),
            _file("config.rs", "driver settings and config directory"),
            _file("container.rs", "container configuration generator"),
            _file("logs.rs", "driver log directory commands"),
            _file("mod.rs", "drivers subcommand router"),
            _folder(
                "ops",
                "install, update, uninstall, doctor, patch, and launch",
                _file("discovery.rs", "installed browser and driver discovery"),
                _file("doctor_launch.rs", "driver health checks and launch helpers"),
                _file("manage.rs", "install, update, uninstall, and path resolution"),
                _file("mod.rs", "driver operation entry points"),
                _file("relocate.rs", "driver relocation and staging"),
                _file("sync.rs", "driver synchronization with installed browsers"),
                _file("tests.rs", "tests of driver operations"),
            ),
        ),
        _file(
            "failure.rs",
            "a command line that does not parse prints the command page, then the error",
        ),
        _file(
            "har.rs",
            "sbrs har convert: exports HAR captures to Burp XML, Netscape cookies, or JSONL",
        ),
        _file("history.rs", "sbrs report history"),
        _file("info.rs", "sbrs version and the info commands"),
        _file("proxy.rs", "sbrs proxy"),
        _file("report.rs", "sbrs report"),
        _folder(
            "session",
            "sbrs session persistent named CDP browser sessions",
            _file("launch.rs", "Chromium launch and CDP discovery"),
            _file("mod.rs", "session subcommand router"),
            _file("model.rs", "session state and registry schema"),
            _file("ops.rs", "click, fill, eval, and session operations"),
            _file("registry.rs", "named session persistence and lock handling"),
            _file("snapshot.rs", "accessibility tree snapshot capture and filtering"),
            _file("tests.rs", "tests of sbrs session"),
        ),
        _file("trace.rs", "sbrs trace show: opens a trace folder's viewer"),
        _file("upgrade.rs", "sbrs upgrade / update command handler"),
    )
    flags = _folder(
        "flags",
        "shared flag structs and environment variable bindings",
        _file(
            "browser_flags.rs",
            "the browser options, their SB_ variables and the settings file",
        ),
        _file(
            "plugin_flags.rs",
            "the --plugin flag, in a struct of its own so that it can complete the plugin names",
        ),
        _file("recorder_flags.rs", "the recorder flags"),
        _file("test_args.rs", "sbrs test"),
        _file("test_session.rs", "the test run sbrs test starts and finishes"),
    )
    mcp_client = _folder(
        "mcp_client",
        "sbrs mcp, the MCP client",
        _file("args.rs", "the client command line"),
        _file("mod.rs", "the mcp_client module"),
        _folder(
            "output",
            "how a tool result is printed",
            _file("tests.rs", "tests of that printing"),
        ),
        _file("output.rs", "prints a tool result"),
    )
    sbrs_bin = _folder(
        "sbrs_bin",
        "helpers split out of sbrs.rs",
        _file("args_types.rs", "parsed CLI argument types"),
        _file("commands.rs", "command dispatch"),
        _file("commands_meta.rs", "command metadata"),
        _file("devtools.rs", "sbrs devtools browser launcher"),
        _file("dispatch.rs", "top-level subcommand dispatch"),
        _folder(
            "handlers",
            "command handlers split by domain",
            _file("mod.rs", "handler re-exports"),
            _file("browser_run.rs", "browser preparation and replay/scenario handlers"),
            _file("commands_misc.rs", "patch, test, PDF, file chooser, and TUI handlers"),
            _file("completions.rs", "shell, IDE, and MCP completion targets"),
            _file("offline.rs", "scaffold, import, and offline command handlers"),
            _file("page_actions.rs", "live page navigation, element, state, and assert handlers"),
            _file("plugins.rs", "plugin management and task execution handlers"),
        ),
        _file("output.rs", "CLI output formatting helpers"),
        _file("runner.rs", "test and script runner dispatch"),
        _file("tests.rs", "tests of sbrs binary dispatch"),
        _file(
            "watch.rs",
            "polling file watcher and affected-test selector for sbrs test --watch",
        ),
    )
    spec = _folder(
        "spec",
        "usage specs, completions, and reference generation",
        _file("completion.rs", "the patched PowerShell completion script"),
        _file(
            "fig.rs",
            "IDE completion specs (usage-ide-completions) and MCP export (usage-mcp-bridge)",
        ),
        _file(
            "plugin_catalog.rs",
            "the plugins with a task as commands of sbrs plugin: a usage-dynamic catalog",
        ),
        _file(
            "reference.rs",
            "renders docs/ecosystem/cli/reference.mdx from the usage spec",
        ),
        _file(
            "runtime_values.rs",
            "the completion words only the running program knows: plugins, presets",
        ),
        _file(
            "strict.rs", "refuses, with status 2, what the parser is too loose about"
        ),
    )
    return [
        args,
        commands,
        _file(
            "compact.rs",
            "standalone token-efficient compact report renderer for CLI output",
        ),
        _file("diagnostic.rs", "the miette report printed when a command fails"),
        flags,
        mcp_client,
        _file("mcp_cmd.rs", "sbrs mcp"),
        _file(
            "man.rs",
            "renders the man pages man/man1/*.1 from the usage specs (tests only)",
        ),
        sbrs_bin,
        _file(
            "self_upgrade.rs",
            "install-method detection, SHA-256 verification, and atomic self-upgrade",
        ),
        spec,
    ]


def cli_install_files():
    """The files of crates/cli/src/mcp_install."""
    return [
        _file(
            "args.rs",
            "the install, uninstall, clients, repair, upgrade and audit command line",
        ),
        _file("entry.rs", "the two server entries backed by mcp-dock-lib-rs"),
        _file(
            "mod.rs",
            "install, uninstall, clients and audit; dispatches repair and upgrade",
        ),
        _file("repair.rs", "sbrs-mcp repair: what is broken in an entry, and the fix"),
        _folder(
            "tests",
            "tests of audit, repair, and upgrade",
            _file("audit.rs", "tests of sbrs-mcp audit"),
            _file("repair.rs", "tests of sbrs-mcp repair"),
            _file("upgrade.rs", "tests of sbrs-mcp upgrade"),
        ),
        _file("tests.rs", "tests against a temporary folder"),
        _file(
            "upgrade.rs",
            "sbrs-mcp upgrade: rewrites the entries, finds the upgrade command",
        ),
    ]


# The repository as it is. Add a line here when a folder appears in src/, crates/ or the
# root; the check (`mise run mdx`, or `--check`) names the folder that is missing.
LAYOUT = D(
    "seleniumbase-rs",
    "the workspace root",
    F(
        "Cargo.toml",
        "the workspace and the library package: version, rust-version 1.101, features",
        highlight=True,
    ),
    F("Cargo.lock", "the locked dependency versions"),
    F("rust-toolchain.toml", "pins Rust 1.101 with clippy and rustfmt"),
    D(
        "src",
        "the library (no binary): both engines, the MCP tools, the library half of the command line",
        F("lib.rs", "the crate root and its public re-exports", highlight=True),
        D(
            "api",
            "BaseCase (base_case.rs, base_case_impls/, base_case_parts/), builders, engines, recording, scenario",
            *api_detail(),
            check="all",
        ),
        D(
            "browser",
            "the launcher, the WebDriver session, driver installers, and downloads",
            *browser_detail(),
            check="all",
        ),
        D(
            "sb_cdp",
            "the pure CDP engine: Browser, Page, Locator, human input, pool, mock",
            *sb_cdp_detail(),
            check="all",
        ),
        D(
            "ext",
            "extension layers: undetected Chrome patching, reporting plugins, and plugin host (feature plugins live in seleniumbase-rs-plugins)",
            *ext_detail(),
            check="all",
        ),
        D(
            "firefox_bidi",
            "driverless Firefox WebDriver BiDi client (no geckodriver)",
            _file("client.rs", "WebSocket BiDi protocol client"),
            _file("helpers.rs", "BiDi serialization and response helpers"),
            _file("mod.rs", "FirefoxBidiBrowser entry point"),
            _file("options.rs", "FirefoxBidiOptions launcher configuration"),
            check="all",
        ),
        D(
            "foundation",
            "shared base types, error handling, core reports, common helpers, storage, and JS assets",
            *foundation_detail(),
            check="all",
        ),
        D("mcp", "the MCP servers cdp, sb and dev, and their tools"),
        D(
            "cli",
            "the library half of sbrs, with no parser: commands.rs, scaffold.rs, scripts/",
            *cli_lib_detail(),
            check="all",
        ),
        D("testing", "the rstest sb fixtures; bdd/: Gherkin through rstest-bdd"),
        D(
            "config",
            "settings, runtime config, browser/test options, proxy and ad-block lists",
        ),
        D(
            "utilities",
            "RetryPolicy, the grid server, Selenium Grid and IDE, the Python importer",
            *utilities_detail(),
            check="all",
        ),
        D("utils", "color, select, and translation helpers"),
        F("drivers.rs", "the WebDriver types behind BaseCase, under this crate's name"),
        F(
            "prelude.rs",
            "curated prelude re-exporting core types, traits, and error helpers",
        ),
        open=True,
        check="all",
    ),
    D(
        "crates",
        "the workspace members besides the library",
        D(
            "cdp",
            "the package seleniumbase-rs-cdp: lean pure-CDP facade with zero WebDriver or driver dependencies",
            F("Cargo.toml", "depends on seleniumbase-rs with default-features = false"),
            F("LICENSE-APACHE", "Apache-2.0 license bundled for standalone packaging"),
            F("LICENSE-MIT", "MIT license bundled for standalone packaging"),
            F("README.md", "crate overview for crates.io and docs.rs"),
            _folder(
                "examples",
                "runnable Pure CDP examples",
                _file(
                    "pure_cdp_quick.rs",
                    "quick Pure CDP navigation and assertion example",
                ),
            ),
            D(
                "src",
                "",
                F(
                    "lib.rs",
                    "re-exports sb_cdp, prelude, undetected, tokio, and shared core types",
                    highlight=True,
                ),
                open=True,
                check="all",
            ),
            open=True,
            check="all",
        ),
        D(
            "cli",
            "the package seleniumbase-rs-cli: the sbrs and sbrs-mcp binaries",
            F(
                "Cargo.toml",
                "default features: mcp-server, mcp-client (opt-in pdf, plugins-builtin)",
            ),
            F("LICENSE-APACHE", "Apache-2.0 license bundled for standalone packaging"),
            F("LICENSE-MIT", "MIT license bundled for standalone packaging"),
            F("README.md", "CLI crate overview for crates.io"),
            _folder(
                "assets",
                "embedded usage spec and man page packaged with the CLI crate",
                _file("sbrs.1", "embedded copy of man/man1/sbrs.1"),
                _file("sbrs.usage.kdl", "embedded copy of completions/sbrs.usage.kdl"),
            ),
            D(
                "src",
                "",
                F("sbrs.rs", "the sbrs command line", highlight=True),
                F("mcp_server.rs", "the sbrs-mcp server", highlight=True),
                F(
                    "sbrs_dev.rs",
                    "the sbrs-dev plugin development CLI (`sbrs-dev plugin new|preview|check`)",
                    highlight=True,
                ),
                F("style.rs", "anstyle, anstream, and owo-colors CLI styling helpers"),
                D(
                    "mcp_install",
                    "sbrs-mcp install, uninstall, clients, repair, upgrade and audit",
                    *cli_install_files(),
                    open=True,
                    check="all",
                ),
                *cli_package_detail(),
                open=True,
                check="all",
            ),
            D("tests", "every test that runs the real sbrs or sbrs-mcp binary"),
            open=True,
            check="all",
        ),
        D(
            "converter",
            "the package seleniumbase-rs-converter: Python, Selenium IDE, Puppeteer and Playwright script conversion and Rust code generation shared with the companion",
        ),
        D(
            "converter-wasm",
            "the standalone WebAssembly build of the converter for the browser extension",
        ),
        D(
            "own-imports",
            "tests that import only seleniumbase_rs: the proof that its re-exports work",
        ),
        D(
            "playwright",
            "the package seleniumbase-rs-playwright: Stealthy Playwright Mode, rustwright attached to a stealthy sb_cdp browser",
        ),
        open=True,
        check="all",
    ),
    D(
        "tests",
        "integration tests of the library",
        D("golden", "compiled into the library"),
        _folder("golden_rust", "expected Rust importer output snapshots", check="none"),
        D("support", "shared with crates/cli/tests"),
        D(
            "offline",
            "mock and offline integration tests, one binary",
            _folder("bdd_import", "BDD and importer offline tests", check="none"),
            _folder(
                "config_policy", "repo policy and config contract tests", check="none"
            ),
            _folder("mcp", "MCP server and client offline tests", check="none"),
            _folder(
                "reporting_plugins", "reporting and plugin offline tests", check="none"
            ),
            _folder("sb_cdp", "pure CDP offline tests", check="none"),
            _folder("settings_layers", "settings layer precedence tests", check="none"),
            _folder("snapshots", "insta snapshots for offline tests", check="none"),
            check="dirs",
        ),
        D(
            "chrome",
            "real-Chrome integration tests, one binary, ignored by default",
            _folder("bdd_parity", "BDD parity real-Chrome tests", check="none"),
            _folder(
                "browser", "browser option and session real-Chrome tests", check="none"
            ),
            _folder("cdp", "pure CDP real-Chrome tests", check="none"),
            _folder("dom", "DOM interaction real-Chrome tests", check="none"),
            _folder("mcp_debug", "MCP debug real-Chrome tests", check="none"),
            _folder("media", "media and download real-Chrome tests", check="none"),
            _folder(
                "recorder_captcha",
                "recorder and captcha real-Chrome tests",
                check="none",
            ),
            check="dirs",
        ),
        _folder(
            "cli_objects_compile",
            "compile checks for generated page objects",
            check="none",
        ),
        _folder(
            "contract_companion", "companion repository contract tests", check="none"
        ),
        _folder("examples_parity", "example parity check helpers", check="none"),
        _folder("features", "Gherkin feature test fixtures", check="none"),
        _folder("fixtures", "shared HTML and data test fixtures", check="none"),
        _folder(
            "standalone",
            "process-isolated and live multi-browser integration test binaries",
            check="none",
        ),
        F(
            "browser_smoke.rs",
            "the WebDriver path against a real Chrome, ignored by default",
        ),
        check="dirs",
    ),
    D(
        "benches",
        "the benchmarks",
        F("cdp_latency.rs", "the pure CDP engine against a real Chrome"),
        F(
            "cdp_profile.rs",
            "HDR latency-percentile profile on the mocked pure CDP engine, feature profiling",
        ),
        F("cpu.rs", "the library's own work, no browser"),
    ),
    D(
        "examples",
        "runnable examples",
        _folder("basics", "introductory WebDriver and BaseCase examples", check="none"),
        _folder("cdp", "pure CDP and stealth browser examples", check="none"),
        _folder(
            "features",
            "screenshots, charts, tours, MasterQA, and cookies examples",
            check="none",
        ),
        _folder(
            "gui_pdf", "GUI automation, PDF, TOTP, and dialog examples", check="none"
        ),
        _folder(
            "local_site", "local HTTP server fixtures shared by examples", check="none"
        ),
        _folder(
            "workflows",
            "record/replay, stealth, accessibility, and CDP workflow examples",
            check="none",
        ),
        check="dirs",
    ),
    D(
        "docs",
        "the pages of this site",
        F("docs.json", "the Docs7 navigation and settings"),
        F("SUMMARY.md", "the mdBook table of contents"),
        D("guides", "step-by-step guides"),
        D("stealth", "stealth layers, advanced guides, and stealth API reference"),
        D("ecosystem", "MCP servers, CLI guides, and integrations"),
        D("plugins", "plugin guides, built-in and community plugins, and plugin API"),
        D("api", "BaseCase, Pure CDP, and testing fixture references"),
        D("settings", "settings, options, and translation guides"),
        D("concepts", "architecture and browser concepts"),
        D("why-rust", "benchmarks, security, comparisons, and Python parity"),
        D("contributing", "contributor and release guides"),
        D("design", "design notes"),
        D("adr", "architecture decision records"),
    ),
    D(
        "parity",
        "the Python parity manifests",
        F("api.toml", "the status of every Python SeleniumBase API"),
        F("upstream.toml", "the upstream version this crate tracks"),
    ),
    D(
        "completions",
        "the usage spec of sbrs",
        F("sbrs.usage.kdl", "generated from crates/cli/src/sbrs.rs"),
    ),
    D(
        "man",
        "the man pages of sbrs and sbrs-mcp, generated from their usage specs",
        D(
            "man1",
            "section 1, user commands",
            F("sbrs.1", "generated; sbrs completions man prints it"),
            F("sbrs-mcp.1", "generated"),
        ),
    ),
    D(
        "contrib",
        "files that are not part of the crate",
        D(
            "mise",
            "mise plugins",
            D("sbrs", "vfox plugin that installs sbrs and sbrs-mcp release binaries"),
        ),
        D("tldr", "draft tldr-pages entries for sbrs, kept to propose upstream"),
        check="dirs",
    ),
    D(
        "apps",
        "desktop GUI applications",
        D("sbrs-desktop", "SeleniumBase Commander Desktop GUI built with Tauri 3"),
    ),
    D(
        "scripts",
        "helper scripts",
        F(
            "check-consumers.sh",
            "mise run contracts: checks what the repositories that build on this crate use",
        ),
        F(
            "sync_docs_metadata.py",
            "mise run sync-docs: keeps README.md, llms.txt, and docs/ metadata blocks in sync with code and manifests",
        ),
        F("test_sync_docs_metadata.py", "unit tests for scripts/sync_docs_metadata.py"),
    ),
    D(
        "tools",
        "scripts for the docs, the parity manifests, Mermaid diagrams, the Linux check and the release archives",
        D(
            "diagrams",
            "native Rust Mermaid diagram validator and SVG renderer built on sebastian",
        ),
        D("mdx-check", "mise run mdx: builds every docs page as Docs7 does"),
        D(
            "parity",
            "extracts, seeds and renders the parity manifest (docs/why-rust/parity.mdx)",
        ),
        D(
            "layout_tree",
            "the tree component that docs_layout_tree.py copies onto the pages",
        ),
        D(
            "linux-check",
            "mise run linux-check: the test suite and the Chrome tests in a Linux container",
        ),
        D(
            "release",
            "build-binaries.sh: the release archives for Linux and macOS Intel",
        ),
        F(
            "docs_layout_tree.py",
            "mise run layout-tree: writes the layout trees of the docs pages",
        ),
        F("docs7_changelog.py", "writes docs/changelog.mdx from CHANGELOG.md"),
        F(
            "generate_gitlab_ci.py",
            "mise run generate-gitlab-ci: generates GitLab CI and mise-upgrade jobs",
        ),
        check="dirs",
    ),
    D(
        "docker",
        "the Linux verification image (Dockerfile.verify, verify-linux.sh) and firefox-check/",
    ),
    D("fuzz", "cargo-fuzz targets for the importers, Selenium IDE files and selectors"),
    _folder(
        ".cargo",
        "the cargo-audit policy",
        _file(
            "audit.toml",
            "advisories ignored by cargo audit; rationales live in deny.toml",
        ),
    ),
    D(
        ".config",
        "configuration of tools",
        F("nextest.toml", "the nextest configuration and its chrome test group"),
    ),
    D(
        "plugins",
        "installable AI coding agent plugins and skill bundle (Antigravity, Claude Code, Codex, Agent Skills)",
        D(
            "seleniumbase-rs",
            "skill, rules, and sbrs-mcp configs for Antigravity, Claude Code, and Codex",
        ),
    ),
    D(".agents", "assistant rules and Codex plugin marketplace catalog"),
    D(".claude-plugin", "Claude Code plugin marketplace catalog"),
    D(
        ".githooks",
        "version-controlled git hooks (enable via mise run install-hooks)",
        F(
            "pre-commit",
            "syncs and checks metadata and layout docs when code or manifests are staged",
        ),
    ),
    D(
        ".github",
        "GitHub Actions",
        D("workflows", "ci, docker, completions, release and upstream-watch"),
    ),
    F(
        ".gitlab-ci.yml",
        "GitLab CI: gate, test, supply-chain and docs jobs, the GitLab security scanners, and the manual msrv and chrome jobs",
    ),
    D(".warp", "the Warp terminal", D("workflows", "the Warp workflows for sbrs")),
    F("Dockerfile", "the sbrs image; its skeleton step lists every target"),
    F("mise.toml", "the tools and the tasks of the repository (mise tasks ls)"),
    F("deny.toml", "the cargo-deny policy"),
    F("clippy.toml", "clippy settings"),
    F("rust-analyzer.toml", "settings for rust-analyzer"),
    F("book.toml", "the mdBook configuration"),
    F("README.md"),
    F("SECURITY.md", "security policy, threat model, and vulnerability reporting"),
    F("CHANGELOG.md", "what changed in each release"),
    F("ROADMAP.md", "what is done and what is missing"),
    F("GEMINI.md", "primary Antigravity instructions and module map"),
    open=True,
    check="dirs",
)


def tracked_paths():
    """Every path git tracks or would add, as POSIX strings relative to the root."""
    try:
        out = local["git"][
            "-C",
            str(ROOT),
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ]()
        return {
            p
            for p in out.split("\0")
            if p and (ROOT / p).exists() and not SKIP_DIRS.intersection(Path(p).parts)
        }
    except (OSError, ProcessExecutionError):
        found = set()
        for here, dirs, files in os.walk(ROOT):
            dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
            for name in files:
                found.add((Path(here) / name).relative_to(ROOT).as_posix())
        return found


def entries_under(paths, prefix):
    """The names directly under `prefix`, each True when it is a folder."""
    start = prefix + "/" if prefix else ""
    found = {}
    for p in paths:
        if p.startswith(start):
            name, sep, _ = p[len(start) :].partition("/")
            found[name] = found.get(name, False) or bool(sep)
    return found


def validate(node, path, paths, problems):
    """Add a problem for every row without a file and every file without a row."""
    entries = entries_under(paths, path)
    for child in node.children:
        child_path = f"{path}/{child.name}" if path else child.name
        on_disk = entries.get(child.name)
        if on_disk is None:
            problems.append(
                f"{child_path}{'/' if child.dir else ''} is in LAYOUT but not in the repository"
            )
        elif on_disk != child.dir:
            problems.append(
                f"{child_path} is a {'folder' if on_disk else 'file'} in the repository, not a {'folder' if child.dir else 'file'}"
            )
        elif child.dir:
            validate(child, child_path, paths, problems)
    if node.check == "none":
        return
    described = {c.name for c in node.children}
    modules = {
        c.name[:-3] for c in node.children if not c.dir and c.name.endswith(".rs")
    }
    for name, is_dir in sorted(entries.items()):
        if name in described or (is_dir and name in modules):
            continue
        if not is_dir and node.check == "dirs":
            continue
        problems.append(
            f"{path + '/' if path else ''}{name}{'/' if is_dir else ''} is in the repository but not in LAYOUT: add a line for it"
        )


def attributes(node, visible):
    parts = [f'name="{node.name}"']
    if node.dir and node.open and visible:
        parts.append("open")
    if node.highlight:
        parts.append("highlight")
    if node.note:
        parts.append(f'note="{node.note}"')
    return " ".join(parts)


def visible_children(node, overview):
    """Children drawn for this tree. Detail rows stay out of the repository-wide tree."""
    if overview:
        return [child for child in node.children if not child.detail]
    return list(node.children)


def check_notes(node, problems):
    for text in (node.name, node.note):
        if any(c in text for c in '"&\n'):
            problems.append(
                f"{node.name}: a name or note may not hold a quote, an ampersand or a newline"
            )
    for child in node.children:
        check_notes(child, problems)


def render_mdx(root, overview=False):
    """The tree as a `<LayoutTree>`, the component of the Docs7 pages."""
    lines = ["<LayoutTree>"]

    def walk(node):
        children = visible_children(node, overview)
        if node.dir and children:
            lines.append(f"<LayoutDir {attributes(node, True)}>")
            for child in children:
                walk(child)
            lines.append("</LayoutDir>")
        elif node.dir:
            lines.append(f"<LayoutDir {attributes(node, False)} />")
        else:
            lines.append(f"<LayoutFile {attributes(node, False)} />")

    walk(root)
    lines.append("</LayoutTree>")
    return "\n".join(lines)


def render_md(root, overview=False):
    """The tree as text in a code block, for a Markdown file that is not on Docs7."""
    rows = []

    def walk(node, prefix, last, top):
        label = node.name + ("/" if node.dir else "")
        rows.append(
            (
                (label if top else prefix + ("└── " if last else "├── ") + label),
                node.note,
            )
        )
        children = visible_children(node, overview)
        if node.dir and node.open and children:
            below = "" if top else prefix + ("    " if last else "│   ")
            for i, child in enumerate(children):
                walk(child, below, i == len(children) - 1, False)

    walk(root, "", True, True)
    width = max(len(left) for left, note in rows if note)
    body = "\n".join(
        f"{left.ljust(width)}  # {note}" if note else left for left, note in rows
    )
    return f"```text\n{body}\n```"


def component_text():
    return COMPONENT_FILE.read_text(encoding="utf-8").strip("\n")


def wrap(markers, body):
    return f"{markers[0]}\n\n{body}\n\n{markers[1]}"


def find_block(text, markers):
    """(start, end) of the first block between the markers, or None."""
    start = text.find(markers[0])
    if start < 0:
        return None
    end = text.find(markers[1], start)
    if end < 0:
        raise ValueError(f"{markers[0]} has no {markers[1]}")
    return start, end + len(markers[1])


def line_of(text, index):
    return text.count("\n", 0, index) + 1


def first_difference(a, b):
    """The 1-based line where two texts first differ."""
    for n, (x, y) in enumerate(zip(a.split("\n"), b.split("\n")), start=1):
        if x != y:
            return n
    return min(a.count("\n"), b.count("\n")) + 2


def pages():
    found = sorted(ROOT.glob("*.md"))
    for path in sorted((ROOT / "docs").rglob("*")):
        if path.suffix in (".md", ".mdx") and not SKIP_DIRS.intersection(
            path.relative_to(ROOT).parts
        ):
            found.append(path)
    return found


def canonical():
    problems = []
    check_notes(LAYOUT, problems)
    validate(LAYOUT, "", tracked_paths(), problems)
    return problems, {
        "mdx": render_mdx(LAYOUT, overview=True),
        "md": render_md(LAYOUT, overview=True),
        "component": component_text(),
    }


def find_tree_blocks(text, kind):
    """Every layout-tree block: (start, end, scope). scope is empty for the whole repository."""
    start_re = MDX_TREE_START if kind == "mdx" else MD_TREE_START
    end_marker = (MDX_TREE_MARKERS if kind == "mdx" else MD_TREE_MARKERS)[1]
    blocks = []
    for match in start_re.finditer(text):
        close = text.find(end_marker, match.end())
        if close < 0:
            raise ValueError(f"{match.group(0)} has no {end_marker}")
        blocks.append((match.start(), close + len(end_marker), match.group(1) or ""))
    return blocks


def lookup(scope):
    """The folder `scope` (a path such as `src/api`) inside LAYOUT."""
    node = LAYOUT
    for part in scope.strip("/").split("/"):
        found = next(
            (child for child in node.children if child.dir and child.name == part), None
        )
        if found is None:
            raise ValueError(f"no folder {scope} in LAYOUT")
        node = found
    return node


def tree_markers(kind, scope):
    if kind == "mdx":
        start = (
            "{/* layout-tree:start */}"
            if not scope
            else f"{{/* layout-tree:start {scope} */}}"
        )
        return (start, MDX_TREE_MARKERS[1])
    start = (
        "<!-- layout-tree:start -->"
        if not scope
        else f"<!-- layout-tree:start {scope} -->"
    )
    return (start, MD_TREE_MARKERS[1])


def tree_body(scope, kind):
    """The rendered tree. An empty scope is the repository; a path is that folder."""
    node = LAYOUT if not scope else lookup(scope)
    overview = not scope
    if kind == "mdx":
        return render_mdx(node, overview=overview)
    return render_md(node, overview=overview)


def sync(path, text, wanted, adopt):
    """The page text with its blocks written again, and what was off about it."""
    notes = []
    rel = path.relative_to(ROOT).as_posix()
    block = find_block(text, COMPONENT_MARKERS)
    if block is not None:
        start, end = block
        fresh = wrap(COMPONENT_MARKERS, wanted["component"])
        if text[start:end] != fresh:
            notes.append(
                f"{rel}:{line_of(text, start)}: the tree component differs from the canonical one (line {first_difference(text[start:end], fresh)} of the block)"
            )
            text = text[:start] + fresh + text[end:]
    for kind in ("mdx", "md"):
        for start, end, scope in reversed(find_tree_blocks(text, kind)):
            body = tree_body(scope, kind)
            fresh = wrap(tree_markers(kind, scope), body)
            if text[start:end] != fresh:
                what = f"layout tree of {scope}" if scope else "layout tree"
                notes.append(
                    f"{rel}:{line_of(text, start)}: the {what} differs from the canonical one (line {first_difference(text[start:end], fresh)} of the block)"
                )
                text = text[:start] + fresh + text[end:]
    if (
        find_block(text, COMPONENT_MARKERS) is None
        and "export const LayoutTree" in text
    ):
        start = text.index("export const LayoutTree")
        end = text.index("\n)\n", text.index("export const LayoutFile =", start)) + 2
        copy = text[start:end]
        if adopt:
            if copy != wanted["component"]:
                notes.append(
                    f"{rel}:{line_of(text, start)}: the tree component differed from the canonical one (line {first_difference(copy, wanted['component'])} of the copy)"
                )
            text = (
                text[:start] + wrap(COMPONENT_MARKERS, wanted["component"]) + text[end:]
            )
            notes.append(
                f"{rel}:{line_of(text, start)}: the tree component is now between markers"
            )
        elif copy != wanted["component"]:
            notes.append(
                f"{rel}:{line_of(text, start)}: the tree component differs from the canonical one (line {first_difference(copy, wanted['component'])} of the copy); it has no markers: run --adopt on this page"
            )
    if "<LayoutTree" in text and "export const LayoutTree" not in text:
        notes.append(
            f"{rel}:{line_of(text, text.index('<LayoutTree'))}: the page uses <LayoutTree> but does not define it; add the tree component"
        )
    return text, notes


def self_test():
    """The scope marker and the detail rows. Runs on every invocation."""
    sample = (
        "{/* layout-tree:start */}\n\nOLD\n\n{/* layout-tree:end */}\n"
        "{/* layout-tree:start src/browser */}\n\nOLD\n\n{/* layout-tree:end */}\n"
    )
    blocks = find_tree_blocks(sample, "mdx")
    assert [scope for _, _, scope in blocks] == ["", "src/browser"], blocks
    browser = lookup("src/browser")
    rendered = render_mdx(browser, overview=False)
    assert 'name="reuse.rs"' in rendered, "src/browser should list reuse.rs"
    assert 'name="playwright.rs"' not in rendered, "src/browser has no playwright.rs"
    overview = render_mdx(LAYOUT, overview=True)
    assert 'name="reuse.rs"' not in overview, (
        "detail rows stay out of the repository tree"
    )
    assert 'name="base_case.rs"' not in overview
    fresh, notes = sync(
        ROOT / "docs" / "contributing" / "developer-guide.mdx",
        sample,
        {"component": ""},
        adopt=False,
    )
    assert "src/browser" in fresh and 'name="launcher.rs"' in fresh, notes
    assert notes, "a stale scoped block must be reported"


app = typer.Typer(
    add_completion=False,
    help="Write the layout trees of the docs pages from one source.",
)


@app.command()
def cli(
    check: Annotated[
        bool,
        typer.Option(
            "--check",
            help="Change nothing; list what differs and exit 1 if anything does.",
        ),
    ] = False,
    adopt: Annotated[
        list[Path] | None,
        typer.Option(
            "--adopt",
            help="Wrap the unmarked tree component of these pages (repeatable).",
        ),
    ] = None,
    show: Annotated[
        str | None,
        typer.Option("--print", help="Print one canonical block (mdx, md, component)."),
    ] = None,
    scope: Annotated[
        str,
        typer.Option(
            "--scope",
            help="With --print mdx or md, render this folder instead of the repo.",
        ),
    ] = "",
) -> int:
    active_modes = sum([bool(check), bool(adopt), bool(show)])
    if active_modes > 1:
        print(
            "tools/docs_layout_tree.py: --check, --adopt, and --print are mutually exclusive",
            file=sys.stderr,
        )
        return 2
    if show is not None and show not in ("mdx", "md", "component"):
        print(
            f"tools/docs_layout_tree.py: invalid --print choice {show!r} (expected mdx, md, or component)",
            file=sys.stderr,
        )
        return 2

    try:
        self_test()
    except AssertionError as error:
        print(f"tools/docs_layout_tree.py: self-test failed: {error}", file=sys.stderr)
        return 1

    problems, wanted = canonical()
    if problems:
        for p in problems:
            print(f"tools/docs_layout_tree.py: {p}", file=sys.stderr)
        return 1
    if scope and show not in ("mdx", "md"):
        print(
            "tools/docs_layout_tree.py: --scope is only for --print mdx or --print md",
            file=sys.stderr,
        )
        return 1
    if show:
        if scope:
            try:
                sys.stdout.write(tree_body(scope, show) + "\n")
            except ValueError as error:
                print(f"tools/docs_layout_tree.py: {error}", file=sys.stderr)
                return 1
        else:
            sys.stdout.write(wanted[show] + "\n")
        return 0

    chosen = [Path(p).resolve() for p in adopt] if adopt else pages()
    failed = False
    for path in chosen:
        text = path.read_text(encoding="utf-8")
        try:
            fresh, notes = sync(path, text, wanted, adopt=bool(adopt))
        except ValueError as e:
            print(f"{path.relative_to(ROOT).as_posix()}: {e}", file=sys.stderr)
            failed = True
            continue
        for note in notes:
            print(note)
        failed = failed or (check and bool(notes))
        if not check and fresh != text:
            with atomic_save(str(path), text_mode=False, overwrite=True) as fh:
                fh.write(fresh.encode("utf-8"))
    return 1 if failed else 0


def main(argv: list[str] | None = None) -> int:
    cmd = typer.main.get_command(app)
    try:
        result = cmd.main(args=argv, standalone_mode=False)
    except click.exceptions.Exit as exc:
        return int(exc.exit_code)
    except click.ClickException as exc:
        exc.show(file=sys.stderr)
        return int(exc.exit_code)
    except SystemExit as exc:
        return int(exc.code) if isinstance(exc.code, int) else 1
    return int(result) if isinstance(result, int) else 0


if __name__ == "__main__":
    raise SystemExit(main())
