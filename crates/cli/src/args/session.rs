//! The arguments of `sbrs session`: persistent named Pure CDP browser sessions.
//!
//! (Plain comments on the structs, not docs: a doc comment on a struct that derives `Args`
//! would be help text.)

// The `session` command: it holds only its own subcommands.
#[derive(Debug, usage::Args)]
pub(crate) struct SessionArgs {
    #[usage(subcommand)]
    pub(crate) command: SessionCommand,
}

#[derive(Debug, usage::Subcommands)]
pub(crate) enum SessionCommand {
    /// Launch or attach a persistent named browser session and navigate to URL.
    ///
    /// Starts a detached Chromium process with remote debugging enabled (or attaches
    /// when `--port` already serves a DevTools endpoint), navigates to URL, and records
    /// the session in `~/.cache/sbrs/sessions.json` (or `$SBRS_SESSION_DIR/sessions.json`).
    /// Global browser options such as `--headless`, `--headed`, `--browser`,
    /// `--user-data-dir`, `--proxy`, `--user-agent`, `--locale`, `--ad-block`, and
    /// `--extension-dir` apply here as well.
    #[usage(
        example = "sbrs session open https://example.com --name work --headless",
        example = "sbrs session open https://example.com --port 9222"
    )]
    Open(SessionOpenArgs),
    /// List registered browser sessions and check whether each endpoint is reachable.
    #[usage(example = "sbrs session list", example = "sbrs session list --json")]
    List(SessionListArgs),
    /// Print an accessibility and interactive-element snapshot with stable refs (`e1`, `e2`, ...).
    ///
    /// Connects to the named or default session over CDP and lists interactive page controls
    /// (or all visible landmarks and content with `--full`). Captured refs are persisted on
    /// the session so follow-up `click` and `fill` calls can target `e1` or `@e1`.
    #[usage(
        example = "sbrs session snapshot",
        example = "sbrs session snapshot --name work --find login --json"
    )]
    Snapshot(SessionSnapshotArgs),
    /// Click an element (CSS/XPath/link selector or snapshot ref like `e1` / `@e1`) in a session.
    #[usage(
        example = "sbrs session click '#submit'",
        example = "sbrs session click e1 --name work"
    )]
    Click(SessionClickArgs),
    /// Fill an input or textarea in a session with VALUE.
    #[usage(
        example = "sbrs session fill '#email' user@example.com",
        example = "sbrs session fill e2 'hello world' --name work"
    )]
    Fill(SessionFillArgs),
    /// Evaluate a JavaScript expression in a session and print the result.
    #[usage(
        example = "sbrs session eval 'document.title'",
        example = "sbrs session eval '({ title: document.title, url: location.href })' --json"
    )]
    Eval(SessionEvalArgs),
    /// Close (or detach from) one or all registered browser sessions.
    #[usage(
        example = "sbrs session close",
        example = "sbrs session close --name work --detach",
        example = "sbrs session close --all"
    )]
    Close(SessionCloseArgs),
}

// The options of `sbrs session open`.
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct SessionOpenArgs {
    /// URL or local file path to open in the session.
    #[usage(value_name = "URL", value_hint = usage::ValueHint::Url)]
    pub(crate) url: String,
    /// Session name in the local registry (default: `default`).
    #[usage(long, value_name = "NAME", value_hint = usage::ValueHint::Other)]
    pub(crate) name: Option<String>,
    /// DevTools debugging port on 127.0.0.1 (0 or omitted picks a free port; an active DevTools port is attached).
    #[usage(long, value_name = "PORT", value_hint = usage::ValueHint::Other)]
    pub(crate) port: Option<u16>,
    /// Print the registered session metadata as JSON.
    #[usage(long, bool_value)]
    pub(crate) json: bool,
}

// The options of `sbrs session list`.
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct SessionListArgs {
    /// Print the session list and liveness status as JSON.
    #[usage(long, bool_value)]
    pub(crate) json: bool,
    /// Remove unreachable sessions from the registry.
    #[usage(long, bool_value)]
    pub(crate) prune: bool,
}

// The options of `sbrs session snapshot`.
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct SessionSnapshotArgs {
    /// Registered session name (default: the active default session).
    #[usage(long, value_name = "NAME", value_hint = usage::ValueHint::Other)]
    pub(crate) name: Option<String>,
    /// Case-insensitive substring filter applied across role, name, tag, selector, and link target.
    #[usage(long, value_name = "TEXT", value_hint = usage::ValueHint::Other)]
    pub(crate) find: Option<String>,
    /// Include non-interactive landmarks, headings, and text elements in addition to controls.
    #[usage(long, bool_value)]
    pub(crate) full: bool,
    /// Print the snapshot as structured JSON.
    #[usage(long, bool_value)]
    pub(crate) json: bool,
}

// The options of `sbrs session click`.
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct SessionClickArgs {
    /// CSS/XPath/link selector or snapshot ref (`e1`, `@e1`) to click.
    #[usage(value_name = "SELECTOR", value_hint = usage::ValueHint::Other)]
    pub(crate) selector: String,
    /// Registered session name (default: the active default session).
    #[usage(long, value_name = "NAME", value_hint = usage::ValueHint::Other)]
    pub(crate) name: Option<String>,
}

// The options of `sbrs session fill`.
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct SessionFillArgs {
    /// CSS/XPath/link selector or snapshot ref (`e1`, `@e1`) of the input or textarea.
    #[usage(value_name = "SELECTOR", value_hint = usage::ValueHint::Other)]
    pub(crate) selector: String,
    /// Text value to fill into the element.
    #[usage(value_name = "VALUE", value_hint = usage::ValueHint::Other)]
    pub(crate) value: String,
    /// Registered session name (default: the active default session).
    #[usage(long, value_name = "NAME", value_hint = usage::ValueHint::Other)]
    pub(crate) name: Option<String>,
}

// The options of `sbrs session eval`.
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct SessionEvalArgs {
    /// JavaScript expression to evaluate in the active page.
    #[usage(value_name = "EXPR", value_hint = usage::ValueHint::Other)]
    pub(crate) expr: String,
    /// Registered session name (default: the active default session).
    #[usage(long, value_name = "NAME", value_hint = usage::ValueHint::Other)]
    pub(crate) name: Option<String>,
    /// Print the evaluated value as JSON.
    #[usage(long, bool_value)]
    pub(crate) json: bool,
}

// The options of `sbrs session close`.
#[derive(Debug, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct SessionCloseArgs {
    /// Registered session name to close (default: the active default session).
    #[usage(
        long,
        value_name = "NAME",
        value_hint = usage::ValueHint::Other,
        conflicts("--all")
    )]
    pub(crate) name: Option<String>,
    /// Close or detach every registered session.
    #[usage(long, bool_value)]
    pub(crate) all: bool,
    /// Remove the session from the registry without shutting down the browser process.
    #[usage(long, bool_value)]
    pub(crate) detach: bool,
}
