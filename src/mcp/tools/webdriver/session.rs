//! Session lifecycle, browser startup planning, and schema helpers for WebDriver MCP tools.

use serde_json::json;

use crate::api::base_case::BaseCase;
use crate::browser::config::{Browser, BrowserConfig, DriverMode};
use crate::config::plugins::PluginSelection;
use crate::error::SeleniumBaseError;
use crate::mcp::ctx::{Ctx, Started, ToolDef};
use crate::mcp::schema::Schema;
use crate::mcp::support::nonempty;
use crate::mcp::tool::{Args, Effect, Output, ToolError};

const WEBDRIVER_BROWSER_CHOICES: &[&str] = &[
    "chrome", "chromium", "edge", "brave", "opera", "vivaldi", "firefox", "safari", "comet", "cft",
    "chs",
];

pub(super) struct StartBrowserPlan {
    pub(super) choice: &'static str,
    pub(super) headless: bool,
    pub(super) uc: bool,
    pub(super) builder: crate::browser::config::BrowserConfigBuilder,
}

/// Parses an optional `plugins` string-array argument as a subset of the
/// operator's enabled [`PluginSelection`], preserving operator plugin options
/// and refusing any plugin not enabled by the operator.
pub(crate) fn parse_plugins_subset(
    args: &Args,
    operator: &PluginSelection,
) -> Result<Option<PluginSelection>, ToolError> {
    let Some(raw) = args.value("plugins") else {
        return Ok(None);
    };
    let Some(items) = raw.as_array() else {
        return Err(ToolError::invalid(
            "plugins",
            "expected an array of plugin name strings",
        ));
    };
    let enabled_list = || {
        if operator.enabled().is_empty() {
            "none".to_owned()
        } else {
            operator.enabled().join(", ")
        }
    };
    let mut subset = PluginSelection::new();
    for item in items {
        let Some(name) = item.as_str().map(str::trim).filter(|name| !name.is_empty()) else {
            return Err(ToolError::invalid(
                "plugins",
                "each element of `plugins` must be a non-empty string",
            ));
        };
        if !operator.enabled().iter().any(|enabled| enabled == name) {
            return Err(ToolError::invalid(
                "plugins",
                format!(
                    "the plugin `{name}` is not enabled for this server: the operator turns \
                     plugins on with `sbrs-mcp --plugin NAME` and no tool argument adds one \
                     (enabled: {})",
                    enabled_list()
                ),
            ));
        }
        if !subset.enabled().iter().any(|chosen| chosen == name) {
            subset = subset.enable(name);
            if let Some(options) = operator.options_of(name) {
                subset = subset.options(name, options.clone());
            }
        }
    }
    Ok(Some(subset))
}

fn parse_webdriver_browser(choice: &str) -> (&'static str, Browser) {
    match choice {
        "chromium" => ("chromium", Browser::Chromium),
        "edge" => ("edge", Browser::Edge),
        "brave" => ("brave", Browser::Brave),
        "opera" => ("opera", Browser::Opera),
        "vivaldi" => ("vivaldi", Browser::Vivaldi),
        "firefox" => ("firefox", Browser::Firefox),
        "safari" => ("safari", Browser::Safari),
        "comet" => ("comet", Browser::Comet),
        "cft" => ("cft", Browser::ChromeForTesting),
        "chs" => ("chs", Browser::ChromeHeadlessShell),
        _ => ("chrome", Browser::Chrome),
    }
}

pub(super) fn build_start_browser_plan(args: &Args) -> Result<StartBrowserPlan, ToolError> {
    let raw_choice = args.choice("browser", WEBDRIVER_BROWSER_CHOICES, "chrome")?;
    let headless = args
        .opt_bool("headless")?
        .unwrap_or(cfg!(target_os = "linux"));
    let incognito = args.bool_or("incognito", /* default = */ false)?;
    let guest = args.bool_or("guest_mode", /* default = */ false)?;
    if incognito && guest {
        return Err(ToolError::invalid(
            "guest_mode",
            "cannot be combined with incognito",
        ));
    }

    let (choice, browser) = parse_webdriver_browser(raw_choice);
    let chromium_family = browser.is_chromium_based();
    // Undetected mode is supported on every Chromium browser except chrome-headless-shell.
    let uc = args.bool_or("uc", /* default = */ true)?
        && chromium_family
        && browser != Browser::ChromeHeadlessShell;

    let mut builder = BrowserConfig::from_env()?
        .into_builder()
        .browser(browser)
        .headless(headless);
    if uc {
        builder = builder.mode(DriverMode::Uc);
    }
    builder = builder.ad_block(args.bool_or("ad_block", /* default = */ false)?);
    if incognito {
        builder = builder.incognito(incognito);
    }
    if chromium_family && guest {
        builder = builder.guest_mode(guest);
    }
    if let Some(proxy) = nonempty(args, "proxy")? {
        builder = builder.proxy(proxy);
    }
    Ok(StartBrowserPlan {
        choice,
        headless,
        uc,
        builder,
    })
}

pub(in crate::mcp) async fn start_browser(
    ctx: Ctx<BaseCase>,
    args: Args,
) -> Result<Output, ToolError> {
    let plan = build_start_browser_plan(&args)?;
    let requested_plugins = ctx.with_plugins(|operator| parse_plugins_subset(&args, operator))?;
    #[cfg_attr(
        not(feature = "plugins"),
        expect(unused_mut, reason = "mutated only when plugins feature is enabled")
    )]
    let mut config = ctx.configure_webdriver_build(plan.builder)?;
    if let Some(subset) = requested_plugins {
        subset.ensure_supported()?;
        #[cfg(feature = "plugins")]
        {
            config.plugins = crate::plugin_host::build(&subset)?.into();
        }
    }

    let started = ctx
        .start(async move { Ok::<_, ToolError>(Box::pin(BaseCase::new(config)).await?) })
        .await?;
    Ok(match started {
        Started::Created => {
            format!(
                "Started WebDriver session (browser={}, headless={}, uc={}).",
                plan.choice, plan.headless, plan.uc
            )
        }
        Started::AlreadyRunning => {
            "A browser session is already running. Call close_browser first.".to_owned()
        }
    }
    .into())
}

pub(in crate::mcp) async fn close_browser(
    ctx: Ctx<BaseCase>,
    _args: Args,
) -> Result<Output, ToolError> {
    if let Some(guard) = ctx.try_session().await {
        crate::mcp::network_watch::clear_session_monitors(
            std::ptr::from_ref(guard.inner()) as usize
        );
    }
    let Some(mut case) = ctx.take().await else {
        return Ok("No browser session was running.".into());
    };
    case.quit().await?;
    Ok("Browser closed.".into())
}

/// The `get_devtools_endpoint` tool, for the WebDriver servers (`sb` and `driver`).
pub(in crate::mcp) fn devtools_endpoint_tool() -> ToolDef<BaseCase> {
    ToolDef::new(
        "get_devtools_endpoint",
        "Get DevTools Endpoint",
        "Report the DevTools endpoint of the running Chromium browser (HTTP address and browser \
         WebSocket URL) and ready-made MCP client configs for chrome-devtools-mcp or Playwright \
         MCP. Reports running=false when no browser runs.",
        Effect::Observe,
        Schema::new(),
        |ctx, _| get_devtools_endpoint(ctx),
    )
}

async fn get_devtools_endpoint(ctx: Ctx<BaseCase>) -> Result<Output, ToolError> {
    let Some(guard) = ctx.try_session().await else {
        return Ok(json!({
            "running": false,
            "hint": "Call start_browser first; the endpoint exists only while a browser runs.",
        })
        .into());
    };
    let endpoint = guard.inner().devtools_endpoint().await?;
    drop(guard);
    let mut answer = endpoint.to_json();
    answer["running"] = json!(true);
    Ok(answer.into())
}

/// The `get_page_info` tool, for the servers that offer it (`sb` and `driver`).
pub(in crate::mcp) fn page_info_tool() -> ToolDef<BaseCase> {
    ToolDef::new(
        "get_page_info",
        "Get Page Info",
        "Report whether a browser is running and, if so, the page's URL, title, origin and user \
         agent.",
        Effect::Observe,
        Schema::new(),
        get_page_info,
    )
}

async fn get_page_info(ctx: Ctx<BaseCase>, _args: Args) -> Result<Output, ToolError> {
    let Some(mut guard) = ctx.try_session().await else {
        return Ok(json!({ "running": false }).into());
    };
    let case = guard.inner_mut();
    let info = async {
        Ok::<_, SeleniumBaseError>(json!({
            "running": true,
            "url": case.current_url().await?,
            "title": case.title().await?,
            "origin": case.origin().await?,
            "user_agent": case.user_agent().await?,
        }))
    }
    .await;
    Ok(info
        .unwrap_or_else(|error| json!({ "running": false, "error": error.to_string() }))
        .into())
}

/// The arguments of `start_browser`, which both servers accept.
pub(in crate::mcp) fn start_schema() -> Schema {
    use crate::mcp::Prop;
    Schema::new()
        .optional(
            "browser",
            Prop::choice(WEBDRIVER_BROWSER_CHOICES, "Which browser").default("chrome"),
        )
        .optional(
            "headless",
            Prop::boolean(
                "Force headless (true) or headed (false); default is headless on Linux only",
            ),
        )
        .optional(
            "uc",
            Prop::boolean(
                "Undetected mode, for sites with bot detection (Chromium-family browsers except chs)",
            )
            .default(true),
        )
        .optional(
            "incognito",
            Prop::boolean("Incognito window").default(false),
        )
        .optional(
            "guest_mode",
            Prop::boolean("Guest profile; cannot be combined with incognito").default(false),
        )
        .optional(
            "ad_block",
            Prop::boolean("Block common ad requests").default(false),
        )
        .optional(
            "proxy",
            Prop::string("SERVER:PORT or USER:PASS@SERVER:PORT"),
        )
        .optional(
            "plugins",
            Prop::string_array(
                "Subset of operator-enabled plugins to activate for this session; omit for all \
                 enabled plugins, pass [] for none",
            ),
        )
}
